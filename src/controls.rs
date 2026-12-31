use crate::geometry::Area;

fn area(right: i32, top: i32, scale: f32) -> Area {
    let px = |n: f32| (n * scale).round() as i32;
    Area {
        x: right - px(318.),
        y: top + px(35.),
        w: px(316.),
        h: px(508.),
    }
}

fn level(x: f32) -> f32 {
    ((x - 50.) / 216.).clamp(0., 1.)
}
fn inside(x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    let dx = x - x.clamp(r, w - r);
    let dy = y - y.clamp(r, h - r);
    dx * dx + dy * dy <= r * r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Bluetooth,
    Wifi,
    Previous,
    Play,
    Next,
    Theme,
    Display,
    Share,
    Project,
    Shot,
    Record,
    Focus,
    BrightnessSlider,
    Mute,
    Volume,
    Output,
    Settings,
}
use Button::*;

// Logical bounds shared by hit testing and the hover highlight.
const BUTTONS: [(Button, f32, f32, f32, f32, f32); 17] = [
    (Bluetooth, 12., 12., 140., 64., 32.),
    (Wifi, 12., 88., 140., 64., 32.),
    (Previous, 175., 106., 38., 34., 12.),
    (Play, 215., 106., 38., 34., 12.),
    (Next, 255., 106., 38., 34., 12.),
    (Theme, 12., 164., 64., 64., 32.),
    (Display, 88., 164., 64., 64., 32.),
    (Share, 164., 164., 64., 64., 32.),
    (Project, 240., 164., 64., 64., 32.),
    (Shot, 12., 240., 64., 64., 32.),
    (Record, 88., 240., 64., 64., 32.),
    (Focus, 164., 240., 140., 64., 32.),
    (BrightnessSlider, 40., 344., 236., 28., 10.),
    (Mute, 17., 420., 31., 28., 10.),
    (Volume, 48., 420., 218., 28., 3.),
    (Output, 266., 420., 26., 28., 10.),
    (Settings, 78., 472., 160., 24., 12.),
];
fn hit(x: f32, y: f32) -> Option<Button> {
    BUTTONS
        .iter()
        .find(|&&(_, l, t, w, h, r)| inside(x - l, y - t, w, h, r))
        .map(|b| b.0)
}

mod brightness;
mod devices;
mod paint;

use crate::{apps, render::Renderer};
use devices::Devices;
pub(crate) use devices::endpoint;
use windows::{
    Win32::{
        Foundation::*,
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Result, w},
};

pub const TOGGLE: u32 = WM_APP + 5;
pub const CLOSE: u32 = WM_APP + 6;
const UPDATED: u32 = WM_APP + 7;

pub struct Controls {
    hwnd: HWND,
    scale: f32,
    devices: Devices,
    hover: Option<Button>,
    drag: Option<(Button, f32)>,
    pub(crate) ready: bool,
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_CAPTURECHANGED {
            let _ = PostMessageW(Some(hwnd), WM_CANCELMODE, WPARAM(0), LPARAM(0));
        }
        if msg == WM_MOUSEACTIVATE {
            return LRESULT(MA_ACTIVATE as isize);
        }
        if msg == WM_CLOSE || (msg == WM_ACTIVATE && wp.0 as u16 == WA_INACTIVE as u16) {
            let _ = PostMessageW(Some(hwnd), CLOSE, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

pub fn create(instance: HINSTANCE) -> Result<HWND> {
    crate::overlay(instance, w!("glasshell.Controls"), Some(window), IDC_ARROW)
}

impl Drop for Controls {
    fn drop(&mut self) {
        println!("Controls closed");
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Controls {
    pub fn open(hwnd: HWND, bar: HWND, renderer: &Renderer) -> Result<Renderer> {
        unsafe {
            let mut r = RECT::default();
            GetWindowRect(bar, &mut r)?;
            let scale = (r.bottom - r.top) as f32 / 32.;
            let a = area(r.right, r.bottom, scale);
            SetWindowPos(hwnd, Some(HWND_TOPMOST), a.x, a.y, a.w, a.h, SWP_NOACTIVATE)?;
            let controls = Self {
                hwnd,
                scale,
                devices: Devices::new(hwnd)?,
                hover: None,
                drag: None,
                ready: false,
            };
            renderer.popup(hwnd, a, scale, crate::render::Panel::Controls(controls))
        }
    }

    fn close(&self) -> Result<()> {
        unsafe { PostMessageW(Some(self.hwnd), CLOSE, WPARAM(0), LPARAM(0)) }
    }

    fn launch(&self, item: Button) -> Result<()> {
        let uri = match item {
            Theme => "ms-settings:personalization-colors",
            Bluetooth => "ms-settings:bluetooth",
            Wifi => "ms-settings:network-wifi",
            BrightnessSlider | Display => "ms-settings:display",
            Project => "ms-settings:project",
            Share => "ms-settings:crossdevice",
            Shot => "ms-screenclip://capture/image?rectangle&auto-save&user-agent=glasshell",
            Record => "ms-screenclip://capture/video?auto-save&user-agent=glasshell",
            Focus => "ms-settings:quiethours",
            Mute | Output | Volume => "ms-settings:sound",
            _ => "ms-settings:",
        };
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.close()?;
        apps::open(uri)
    }

    fn value(&self, item: Button) -> Option<f32> {
        let s = &self.devices.state;
        match item {
            BrightnessSlider => s.light,
            Volume => s.sound,
            _ => None,
        }
    }

    fn activate(&self, item: Button, settings: bool, value: f32) -> Result<()> {
        let s = &self.devices.state;
        let command = match item {
            Bluetooth => s.bluetooth.is_some(),
            Wifi => s.wifi.is_some(),
            Volume | Mute => s.sound.is_some(),
            BrightnessSlider => s.light.is_some(),
            Previous | Play | Next => {
                let i = match item {
                    Previous => 0,
                    Play => 1,
                    _ => 2,
                };
                if !s.song.as_ref().is_some_and(|m| m.enabled[i]) {
                    return Ok(());
                }
                true
            }
            _ => false,
        };
        if settings || !command || !self.devices.send(item, value) {
            self.launch(item)?;
        }
        Ok(())
    }

    pub fn message(&mut self, msg: &MSG) -> Result<bool> {
        let x = msg.lParam.0 as i16 as f32 / self.scale;
        let y = (msg.lParam.0 >> 16) as i16 as f32 / self.scale;
        let current = hit(x, y);
        unsafe {
            match msg.message {
                UPDATED => {
                    if !self.devices.update() {
                        return Ok(false);
                    }
                    let s = &self.devices.state;
                    if !self.ready {
                        self.ready = true;
                        println!(
                            "Controls ready: brightness {:?}, volume {:?}, mute {}, Bluetooth {:?}, Wi-Fi {:?}, dark {:?}, media {}",
                            s.light,
                            s.sound,
                            s.muted,
                            s.bluetooth,
                            s.wifi,
                            s.dark,
                            s.song.is_some()
                        );
                    }
                    if let Some(item) = s.error
                        && !matches!(item, Previous | Next | Play)
                    {
                        self.launch(item)?;
                    }
                }
                WM_MOUSEMOVE | WM_MOUSELEAVE => {
                    if let Some((_, v)) = &mut self.drag {
                        if msg.message == WM_MOUSELEAVE || *v == level(x) {
                            return Ok(false);
                        }
                        *v = level(x);
                    } else {
                        let hover = if msg.message == WM_MOUSELEAVE {
                            None
                        } else {
                            current
                        };
                        if self.hover == hover {
                            return Ok(false);
                        }
                        self.hover = hover;
                        if hover.is_some() {
                            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: self.hwnd,
                                ..Default::default()
                            });
                        }
                    }
                }
                WM_CANCELMODE => return Ok(self.drag.take().is_some()),
                WM_LBUTTONDOWN => {
                    if let Some(b) = current
                        && self.value(b).is_some()
                    {
                        SetCapture(self.hwnd);
                        self.drag = Some((b, level(x)));
                    } else {
                        return Ok(false);
                    }
                }
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    if let Some((item, _)) = self.drag.take() {
                        let _ = ReleaseCapture();
                        self.activate(item, false, level(x))?;
                    } else if let Some(item) = current {
                        self.activate(item, msg.message == WM_RBUTTONUP, level(x))?;
                    } else if !inside(x - 164., y - 12., 140., 140., 31.)
                        && !inside(x - 12., y - 316., 292., 64., 21.)
                        && !inside(x - 12., y - 392., 292., 64., 21.)
                    {
                        self.close()?;
                    } else {
                        return Ok(false);
                    }
                }
                WM_KEYDOWN => {
                    let key = VIRTUAL_KEY(msg.wParam.0 as u16);
                    if key == VK_ESCAPE {
                        self.close()?;
                        return Ok(false);
                    }
                    if key == VK_TAB {
                        let n = BUTTONS.len();
                        let back = GetKeyState(VK_SHIFT.0 as i32) < 0;
                        let i = BUTTONS.iter().position(|b| Some(b.0) == self.hover).map_or(
                            if back { n - 1 } else { 0 },
                            |i| {
                                if back { (i + n - 1) % n } else { (i + 1) % n }
                            },
                        );
                        self.hover = Some(BUTTONS[i].0);
                    } else if let Some(item) = self.hover {
                        let v = self.value(item);
                        if matches!(key, VK_RETURN | VK_SPACE) {
                            self.activate(item, false, v.unwrap_or(0.))?;
                        } else if let Some(v) = v
                            && matches!(key, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN)
                        {
                            self.activate(
                                item,
                                false,
                                (v + if matches!(key, VK_UP | VK_RIGHT) {
                                    0.05
                                } else {
                                    -0.05
                                })
                                .clamp(0., 1.),
                            )?;
                        } else {
                            return Ok(false);
                        }
                    } else {
                        return Ok(false);
                    }
                }
                _ => {
                    DispatchMessageW(msg);
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_media_buttons_and_audio_output_from_volume() {
        assert_eq!(hit(234., 124.), Some(Play));
        assert_eq!(hit(158., 120.), None);
        assert_eq!(hit(158., 433.), Some(Volume));
        assert_eq!(hit(120., 333.), None);
        assert_eq!(hit(33., 411.), None);
        assert_eq!(hit(51., 358.), Some(BrightnessSlider));
        assert_eq!(hit(276., 434.), Some(Output));
        assert_eq!(hit(33., 432.), Some(Mute));
        assert_eq!(hit(158., 386.), None);
        assert_eq!(hit(12., 12.), None);
    }
    #[test]
    fn glass_bounds_include_twelve_pixels_for_the_shadow() {
        assert_eq!(
            area(1920, 32, 1.),
            Area {
                x: 1602,
                y: 67,
                w: 316,
                h: 508
            }
        );
        assert_eq!(
            area(960, 16, 0.5),
            Area {
                x: 801,
                y: 34,
                w: 158,
                h: 254
            }
        );
    }
    #[test]
    fn slider_clamps_dragging_outside_track() {
        assert_eq!(level(4.), 0.);
        assert_eq!(level(158.), 0.5);
        assert_eq!(level(310.), 1.);
    }
    #[test]
    fn transparent_corners_do_not_toggle_radios() {
        assert!(!inside(3., 3., 140., 64., 32.));
        assert!(inside(5., 32., 140., 64., 32.));
        assert!(!inside(142., 32., 140., 64., 32.));
    }
}
