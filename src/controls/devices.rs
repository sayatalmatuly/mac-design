use super::{Button, UPDATED, brightness::Brightness};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};
use windows::{
    Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState},
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Sessions,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
    },
    Win32::{
        Foundation::*,
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
        System::{Com::*, Registry::*, WinRT::*},
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::{Result, w},
};

#[derive(Default, PartialEq, Clone)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub enabled: [bool; 3],
}

#[derive(Default, PartialEq, Clone)]
pub struct State {
    pub bluetooth: Option<bool>,
    pub wifi: Option<bool>,
    pub dark: Option<bool>,
    pub light: Option<f32>,
    pub sound: Option<f32>,
    pub muted: bool,
    pub song: Option<Song>,
    pub error: Option<Button>,
}

pub struct Devices {
    pub state: State,
    tx: Sender<(Button, f32)>,
    rx: Receiver<State>,
}

fn dark() -> Option<bool> {
    let mut light = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut light as *mut u32).cast()),
            Some(&mut 4),
        )
    };
    (status == ERROR_SUCCESS).then_some(light == 0)
}

pub(crate) fn endpoint(audio: &IMMDeviceEnumerator) -> Result<IAudioEndpointVolume> {
    unsafe {
        audio
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_ALL, None)
    }
}

fn song(manager: &Sessions) -> Result<Song> {
    let session = manager.GetCurrentSession()?;
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let playback = session.GetPlaybackInfo()?;
    let controls = playback.Controls()?;
    Ok(Song {
        title: props.Title()?.to_string_lossy(),
        artist: props.Artist()?.to_string_lossy(),
        playing: playback.PlaybackStatus()? == Playback::Playing,
        enabled: [
            controls.IsPreviousEnabled()?,
            controls.IsPlayPauseToggleEnabled()?,
            controls.IsNextEnabled()?,
        ],
    })
}

fn enabled(radio: &Radio) -> Option<bool> {
    match radio.State().ok()? {
        RadioState::On => Some(true),
        RadioState::Off => Some(false),
        _ => None,
    }
}

fn run(hwnd: isize, requests: Receiver<(Button, f32)>, updates: Sender<State>) {
    use Button::*;
    let display = Brightness::detect();
    let audio: Option<IMMDeviceEnumerator> =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
    let media = Sessions::RequestAsync().and_then(|op| op.join()).ok();
    let radios = Radio::GetRadiosAsync().and_then(|op| op.join()).ok();
    let radio = |kind| radios.as_ref()?.into_iter().find(|r| r.Kind() == Ok(kind));
    let bluetooth = radio(RadioKind::Bluetooth);
    let wifi = radio(RadioKind::WiFi);
    let mut last = None;
    let mut error = None;
    loop {
        let speaker = audio.as_ref().and_then(|a| endpoint(a).ok());
        let state = State {
            bluetooth: bluetooth.as_ref().and_then(enabled),
            wifi: wifi.as_ref().and_then(enabled),
            light: display.as_ref().and_then(Brightness::value),
            sound: speaker
                .as_ref()
                .and_then(|a| unsafe { a.GetMasterVolumeLevelScalar().ok() }),
            muted: speaker
                .as_ref()
                .is_some_and(|a| unsafe { a.GetMute().is_ok_and(|v| v.as_bool()) }),
            dark: dark(),
            song: media.as_ref().and_then(|m| song(m).ok()),
            error: error.take(),
        };
        if last.as_ref() != Some(&state) {
            if updates.send(state.clone()).is_err() {
                break;
            }
            last = Some(state);
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), UPDATED, WPARAM(0), LPARAM(0));
            }
        }
        let (item, value) = match requests.recv_timeout(Duration::from_secs(2)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        let execute = || -> Option<()> {
            match item {
                Bluetooth | Wifi => {
                    if value < 0. {
                        return None;
                    }
                    let radio = if item == Bluetooth {
                        bluetooth.as_ref()?
                    } else {
                        wifi.as_ref()?
                    };
                    let new = if enabled(radio)? {
                        RadioState::Off
                    } else {
                        RadioState::On
                    };
                    if radio.SetStateAsync(new).ok()?.join().ok()? != RadioAccessStatus::Allowed {
                        return None;
                    }
                }
                BrightnessSlider => display.as_ref()?.set(value).ok()?,
                Volume | Mute => unsafe {
                    let a = endpoint(audio.as_ref()?).ok()?;
                    if item == Mute {
                        a.SetMute(!a.GetMute().ok()?.as_bool(), std::ptr::null())
                            .ok()?;
                    } else {
                        a.SetMasterVolumeLevelScalar(value, std::ptr::null()).ok()?;
                    }
                },
                Previous | Play | Next => {
                    let session = media.as_ref()?.GetCurrentSession().ok()?;
                    let op = match item {
                        Previous => session.TrySkipPreviousAsync(),
                        Next => session.TrySkipNextAsync(),
                        _ => session.TryTogglePlayPauseAsync(),
                    }
                    .ok()?;
                    if !op.join().ok()? {
                        return None;
                    }
                }
                _ => return None,
            }
            Some(())
        };
        if execute().is_none() {
            error = Some(item)
        }
    }
}

impl Devices {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let (tx, requests) = mpsc::channel();
        let (updates, rx) = mpsc::channel();
        let handle = hwnd.0 as isize;
        std::thread::Builder::new()
            .name("controls".into())
            .spawn(move || unsafe {
                if RoInitialize(RO_INIT_MULTITHREADED).is_ok() {
                    run(handle, requests, updates);
                    RoUninitialize();
                }
            })?;
        Ok(Self {
            state: State::default(),
            tx,
            rx,
        })
    }

    pub fn update(&mut self) -> bool {
        if let Some(state) = self.rx.try_iter().last() {
            self.state = state;
            return true;
        }
        false
    }

    pub fn send(&self, item: Button, value: f32) -> bool {
        if matches!(item, Button::Wifi | Button::Bluetooth) {
            let tx = self.tx.clone();
            return Radio::RequestAccessAsync()
                .and_then(|access| {
                    access.when(move |result| {
                        let allowed = result == Ok(RadioAccessStatus::Allowed);
                        let _ = tx.send((item, if allowed { 1. } else { -1. }));
                    })
                })
                .is_ok();
        }
        self.tx.send((item, value)).is_ok()
    }
}

#[test]
#[ignore = "requires an internal WMI display and audio output, reapplies current levels"]
fn reapply_current_brightness_and_volume() -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        let result = (|| {
            let Some(display @ Brightness::Internal(_)) = Brightness::detect() else {
                panic!("No internal display");
            };
            let level = display.value().expect("brightness");
            display.set(level)?;
            assert_eq!(display.value(), Some(level));
            let audio = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let speaker = endpoint(&audio)?;
            let volume = speaker.GetMasterVolumeLevelScalar()?;
            let mute = speaker.GetMute()?;
            speaker.SetMasterVolumeLevelScalar(volume, std::ptr::null())?;
            assert!((speaker.GetMasterVolumeLevelScalar()? - volume).abs() < 0.001);
            assert_eq!(speaker.GetMute()?, mute);
            Ok(())
        })();
        RoUninitialize();
        result
    }
}
