use crate::{
    apps::{self, App},
    dock,
    geometry::Area,
    render::{Renderer, Surface},
};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::*,
        Globalization::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
        Media::Audio::{Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator},
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            Registry::*,
            SystemInformation::GetLocalTime,
            Threading::*,
        },
        UI::{
            Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, Owned, PCWSTR, Result, w},
};

const CALLBACK: u32 = WM_APP + 2;
pub const REPOSITION: u32 = WM_APP + 3;
pub const REREGISTER: u32 = WM_APP + 4;

pub struct AppBar(APPBARDATA);

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CLOSE => {
                let _ = EndMenu();
                PostQuitMessage(0);
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            CALLBACK if wp.0 as u32 == ABN_POSCHANGED => {
                let _ = PostMessageW(Some(hwnd), REPOSITION, WPARAM(0), LPARAM(0));
            }
            m if m >= 0xc000 && m == RegisterWindowMessageW(w!("TaskbarCreated")) => {
                let _ = PostMessageW(Some(hwnd), REREGISTER, WPARAM(0), LPARAM(0));
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

impl AppBar {
    pub fn new(instance: HINSTANCE) -> Result<Self> {
        let hwnd = crate::overlay(instance, w!("glasshell.MenuBar"), Some(window), IDC_ARROW)?;
        let mut bar = Self(APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uCallbackMessage: CALLBACK,
            uEdge: ABE_TOP,
            ..Default::default()
        });
        bar.register()?;
        Ok(bar)
    }

    pub fn register(&mut self) -> Result<()> {
        unsafe {
            if SHAppBarMessage(ABM_NEW, &mut self.0) == 0 {
                return Err(Error::new(E_FAIL, "Cannot register the menu AppBar"));
            }
            self.0.rc = RECT::default();
            self.position()?;
        }
        Ok(())
    }

    pub fn hwnd(&self) -> HWND {
        self.0.hWnd
    }

    pub fn position(&mut self) -> Result<bool> {
        unsafe {
            let width = GetSystemMetrics(SM_CXSCREEN);
            let height = (32. * dock::scale(width, GetSystemMetrics(SM_CYSCREEN))).round() as i32;
            let mut data = self.0;
            data.rc = RECT {
                right: width,
                bottom: height,
                ..Default::default()
            };
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            data.rc = top_edge(data.rc, height);
            // ABM_SETPOS itself broadcasts ABN_POSCHANGED.
            if data.rc == self.0.rc {
                return Ok(false);
            }
            SHAppBarMessage(ABM_SETPOS, &mut data);
            let r = data.rc;
            if r.right <= r.left || r.bottom <= r.top {
                return Err(Error::new(E_FAIL, "No space for menu bar"));
            }
            SetWindowPos(
                self.hwnd(),
                Some(HWND_TOPMOST),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE,
            )?;
            SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut data);
            self.0 = data;
            Ok(true)
        }
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut self.0);
            let _ = DestroyWindow(self.hwnd());
        }
    }
}

fn open_key(root: HKEY, path: PCWSTR) -> Result<Owned<HKEY>> {
    unsafe {
        let mut key = HKEY::default();
        RegOpenKeyExW(root, path, None, KEY_READ, &mut key).ok()?;
        Ok(Owned::new(key))
    }
}

// shortcut: ConsentStore only sees access recorded by Windows, replace when a public system-wide sensor API exists.
fn sensor_active(root: HKEY, path: PCWSTR, packaged: bool) -> bool {
    let Ok(key) = open_key(root, path) else {
        return false;
    };
    unsafe {
        let mut buf = [0; 256];
        for i in 0.. {
            if RegEnumKeyW(*key, i, Some(&mut buf)) != ERROR_SUCCESS {
                break;
            }
            let name = PCWSTR(buf.as_ptr());
            if packaged && name.as_wide() == w!("NonPackaged").as_wide() {
                if sensor_active(*key, name, false) {
                    return true;
                }
                continue;
            }
            let time = |field: PCWSTR| {
                let mut value = 0u64;
                let mut size = 8;
                let status = RegGetValueW(
                    *key,
                    name,
                    field,
                    RRF_RT_REG_QWORD,
                    None,
                    Some((&mut value as *mut u64).cast()),
                    Some(&mut size),
                );
                (status == ERROR_SUCCESS).then_some(value)
            };
            if in_use(time(w!("LastUsedTimeStart")), time(w!("LastUsedTimeStop"))) {
                return true;
            }
        }
    }
    false
}

struct Sensors {
    root: Owned<HKEY>,
    event: Owned<HANDLE>,
}

impl Sensors {
    fn new() -> Result<Self> {
        Ok(Self {
            root: open_key(
                HKEY_CURRENT_USER,
                w!(
                    "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore"
                ),
            )?,
            event: unsafe { Owned::new(CreateEventW(None, false, true, None)?) },
        })
    }

    fn change(&self) -> Option<(bool, bool)> {
        unsafe {
            if WaitForSingleObject(*self.event, 0) != WAIT_OBJECT_0 {
                return None;
            }
            if RegNotifyChangeKeyValue(
                *self.root,
                true,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                Some(*self.event),
                true,
            )
            .is_err()
            {
                let _ = SetEvent(*self.event);
            }
            Some((
                sensor_active(*self.root, w!("microphone"), true),
                sensor_active(*self.root, w!("webcam"), true),
            ))
        }
    }
}

fn top_edge(mut rc: RECT, height: i32) -> RECT {
    rc.bottom = rc.top + height;
    rc
}

fn native_key(heading: &str, item: &str) -> Option<char> {
    let (_, key) = item.split_once('&')?;
    let key = key.chars().next()?;
    let name = item.replacen('&', "", 1).to_lowercase();
    matches!(
        (heading, name.trim()),
        ("Файл", "файл" | "file" | "fichier")
            | ("Правка", "правка" | "edit" | "édition")
            | ("Вид", "вид" | "view" | "affichage" | "présentation")
            | ("Окно", "окно" | "window" | "fenêtre")
    )
    .then_some(key)
}

fn in_use(start: Option<u64>, stop: Option<u64>) -> bool {
    matches!(start, Some(1..)) && stop == Some(0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Logo,
    App,
    Menu(&'static str),
    More,
    Display,
    Mic,
    Camera,
    Bluetooth,
    Wifi,
    Battery,
    Sound,
    Mixer,
    Language,
    Search,
    Settings,
    Clock,
}

struct Slot {
    item: Item,
    left: f32,
    right: f32,
}

pub struct MenuBar {
    pub hwnd: HWND,
    area: Area,
    scale: f32,
    surface: Surface,
    write: IDWriteFactory,
    regular: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    slots: Vec<Slot>,
    hover: Option<Item>,
    pub collapsed: bool,
    pub target: HWND,
    app: Option<App>,
    title: String,
    language: String,
    clock: String,
    battery: Option<u8>,
    settings: HWND,
    sensors: Option<Sensors>,
    active: (bool, bool),
    audio: Option<IMMDeviceEnumerator>,
    speaker: Option<IAudioEndpointVolume>,
    check_output: Instant,
    volume: Option<(u8, bool)>,
}

fn volume(output: &IAudioEndpointVolume) -> Option<(u8, bool)> {
    unsafe {
        let level = output.GetMasterVolumeLevelScalar().ok()?;
        Some((
            (level * 100.).round() as u8,
            output.GetMute().ok()?.as_bool(),
        ))
    }
}

fn language(layout: HKL) -> String {
    let mut buf = [0; 10];
    let n = unsafe {
        GetLocaleInfoW(
            layout.0 as u32 & 0xffff,
            LOCALE_SISO639LANGNAME,
            Some(&mut buf),
        )
    };
    if n < 2 {
        return "–".into();
    }
    String::from_utf16_lossy(&buf[..n as usize - 1]).to_uppercase()
}

fn clock() -> String {
    unsafe {
        let now = GetLocalTime();
        let mut buf = [0; 64];
        let n = GetDateFormatEx(
            [w!("ru-RU"), w!("en-US"), w!("fr-FR")][crate::locale::current()],
            Default::default(),
            Some(&now),
            w!("ddd d MMM"),
            Some(&mut buf),
            None,
        );
        let day = String::from_utf16_lossy(&buf[..(n - 1).max(0) as usize]);
        format!("{day}  {:02}:{:02}", now.wHour, now.wMinute)
    }
}

impl MenuBar {
    pub fn new(bar: &AppBar, renderer: &Renderer, settings: HWND) -> Result<Self> {
        let r = bar.0.rc;
        let area = Area {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        };
        let scale = area.h as f32 / 32.;
        let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let font = |weight| unsafe {
            let f = write.CreateTextFormat(
                w!("Segoe UI Variable"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.,
                w!("ru-RU"),
            )?;
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok::<_, Error>(f)
        };
        Ok(Self {
            hwnd: bar.hwnd(),
            area,
            scale,
            surface: renderer.gpu.panel(bar.hwnd(), area, scale)?,
            regular: font(DWRITE_FONT_WEIGHT_NORMAL)?,
            bold: font(DWRITE_FONT_WEIGHT_BOLD)?,
            write,
            slots: vec![],
            hover: None,
            collapsed: false,
            target: HWND::default(),
            app: None,
            title: crate::locale::tr("Рабочий стол").into(),
            settings,
            battery: None,
            language: String::new(),
            clock: String::new(),
            sensors: Sensors::new().ok(),
            active: (false, false),
            audio: None,
            speaker: None,
            check_output: Instant::now(),
            volume: None,
        })
    }

    pub fn affinity(&self, live: bool) -> Result<()> {
        unsafe {
            SetWindowDisplayAffinity(
                self.hwnd,
                if live {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                },
            )
        }
    }

    pub fn visible(&mut self, show: bool) -> Result<()> {
        if show {
            self.update()?;
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        Ok(())
    }

    fn bind_output(&mut self) {
        self.speaker = self
            .audio
            .as_ref()
            .and_then(|a| crate::controls::endpoint(a).ok());
        self.check_output = Instant::now() + Duration::from_secs(2);
    }

    pub fn preferences(&mut self, collapsed: bool, show_volume: bool) -> Result<()> {
        self.collapsed = collapsed;
        if show_volume && self.audio.is_none() {
            self.audio = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
        } else if !show_volume {
            self.audio = None;
        }
        self.bind_output();
        self.volume = self.speaker.as_ref().and_then(volume);
        if self.target == self.settings {
            self.title = crate::locale::tr("Настройки glasshell").into();
        }
        if self.target == unsafe { GetShellWindow() } {
            self.title = crate::locale::tr("Рабочий стол").into();
        }
        self.layout()?;
        self.draw()
    }

    pub fn update(&mut self) -> Result<()> {
        unsafe {
            let fg = GetForegroundWindow();
            let mut dirty = false;
            let mut pid = 0;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if !fg.is_invalid()
                && (pid != std::process::id() || fg == self.settings)
                && fg != self.target
            {
                self.target = fg;
                self.app = apps::from_window(fg)?;
                let name = if fg == self.settings {
                    crate::locale::tr("Настройки glasshell")
                } else if fg == GetShellWindow() {
                    crate::locale::tr("Рабочий стол")
                } else {
                    self.app.as_ref().map_or("Windows", App::name)
                };
                self.title = name.chars().take(24).collect();
                if name.len() > self.title.len() {
                    self.title.push('…');
                }
                dirty = true;
            }
            let lang = language(GetKeyboardLayout(GetWindowThreadProcessId(
                self.target,
                None,
            )));
            let time = clock();
            let mut power = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
            let battery = (windows::Win32::System::Power::GetSystemPowerStatus(&mut power).is_ok()
                && power.BatteryFlag & 128 == 0
                && power.BatteryLifePercent <= 100)
                .then_some(power.BatteryLifePercent);
            if self.battery != battery {
                self.battery = battery;
                dirty = true;
            }
            let active = self
                .sensors
                .as_ref()
                .and_then(Sensors::change)
                .unwrap_or(self.active);
            // Rebinding the default output is much slower than reading the current volume.
            if self.audio.is_some() && Instant::now() >= self.check_output {
                self.bind_output();
            }
            let level = self.speaker.as_ref().and_then(volume);
            if dirty
                || lang != self.language
                || time != self.clock
                || active != self.active
                || level != self.volume
            {
                self.language = lang;
                self.clock = time;
                self.active = active;
                self.volume = level;
                self.layout()?;
                self.draw()?;
            }
            Ok(())
        }
    }

    pub fn message(&mut self, msg: &MSG, gpu: &crate::render::Gpu) -> Result<()> {
        unsafe {
            match msg.message {
                WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONUP => {
                    let x = (msg.lParam.0 as i16) as f32 / self.scale;
                    let slot = self.slots.iter().find(|s| (s.left..s.right).contains(&x));
                    if msg.message == WM_LBUTTONUP {
                        if let Some(s) = slot
                            && let Err(e) = self.click(s.item, s.left, gpu)
                        {
                            eprintln!("Menu command: {e}");
                        }
                        return Ok(());
                    }
                    let hover = if msg.message == WM_MOUSELEAVE {
                        None
                    } else {
                        slot.map(|s| s.item)
                    };
                    if hover != self.hover {
                        if hover.is_some() {
                            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: self.hwnd,
                                ..Default::default()
                            })?;
                        }
                        self.hover = hover;
                        self.draw()?;
                    }
                }
                _ => {
                    DispatchMessageW(msg);
                }
            }
        }
        Ok(())
    }
}

// Ask the owner to open its menu so it can populate dynamic and owner-drawn entries.
fn native_menu(target: HWND, heading: &str) -> Result<bool> {
    unsafe {
        let menu = GetMenu(target);
        if menu.is_invalid() {
            return Ok(false);
        }
        for i in 0..GetMenuItemCount(Some(menu)) {
            let mut buf = [0; 128];
            let len = GetMenuStringW(menu, i as u32, Some(&mut buf), MF_BYPOSITION);
            if len > 0
                && !GetSubMenu(menu, i).is_invalid()
                && GetMenuState(menu, i as u32, MF_BYPOSITION) & MFS_DISABLED.0 == 0
                && let Some(key) =
                    native_key(heading, &String::from_utf16_lossy(&buf[..len as usize]))
            {
                PostMessageW(
                    Some(target),
                    WM_SYSCOMMAND,
                    WPARAM(SC_KEYMENU as usize),
                    LPARAM(key as isize),
                )?;
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn focused_edit(target: HWND) -> Option<HWND> {
    unsafe {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(GetWindowThreadProcessId(target, None), &mut info).ok()?;
        let mut buf = [0; 64];
        let len = GetClassNameW(info.hwndFocus, &mut buf);
        let name = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        (name == "edit" || name.starts_with("richedit")).then_some(info.hwndFocus)
    }
}

impl MenuBar {
    fn click(&mut self, item: Item, left: f32, gpu: &crate::render::Gpu) -> Result<()> {
        use Item::*;
        match item {
            More => {
                self.collapsed = !self.collapsed;
                self.layout()?;
                return self.draw();
            }
            Wifi => return apps::open("ms-settings:network-wifi"),
            Battery => return apps::open("ms-settings:powersleep"),
            Display => return apps::open("ms-settings:display"),
            Mic => return apps::open("ms-settings:privacy-microphone"),
            Camera => return apps::open("ms-settings:privacy-webcam"),
            Bluetooth => return apps::open("ms-settings:bluetooth"),
            Sound => return apps::open("ms-settings:sound"),
            Mixer => return apps::open("ms-settings:apps-volume"),
            Search | Settings => {
                return unsafe {
                    PostMessageW(
                        Some(self.hwnd),
                        if item == Search {
                            crate::search::TOGGLE
                        } else {
                            crate::controls::TOGGLE
                        },
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
            }
            Clock => return apps::open("ms-settings:dateandtime"),
            _ => {}
        }
        unsafe {
            self.update()?;
            let target = self.target;
            if !matches!(item, Logo) && (target.is_invalid() || GetForegroundWindow() != target) {
                return self.update();
            }
            if let Menu(heading) = item
                && native_menu(target, heading)?
            {
                return Ok(());
            }
            let popup = Owned::new(CreatePopupMenu()?);
            let add = |id: usize, label: &str| {
                let label = if id < 10 || item == Logo || label == "О программе" {
                    crate::locale::tr(label)
                } else {
                    label
                };
                AppendMenuW(
                    *popup,
                    if id == 0 { MF_GRAYED } else { MF_STRING },
                    id,
                    &HSTRING::from(label.replace('&', "&&")),
                )
            };
            let mut layouts = Vec::new();
            let mut windows = Vec::new();
            let mut edit = None;
            let style = GetWindowLongW(target, GWL_STYLE) as u32;
            let normal =
                self.app.is_some() && target != GetShellWindow() && style & WS_SYSMENU.0 != 0;
            match item {
                Logo => {
                    add(11, "Об этом компьютере")?;
                    AppendMenuW(*popup, MF_SEPARATOR, 0, None)?;
                    add(10, "Настройки glasshell")?;
                    add(12, "Microsoft Store")?;
                    add(1, "Параметры Windows")?;
                    AppendMenuW(*popup, MF_SEPARATOR, 0, None)?;
                    add(13, "Недавние документы")?;
                    add(14, "Диспетчер задач")?;
                    AppendMenuW(*popup, MF_SEPARATOR, 0, None)?;
                    add(15, "Питание…")?;
                    add(16, "Заблокировать экран")?;
                    AppendMenuW(*popup, MF_SEPARATOR, 0, None)?;
                    add(2, "Выйти из glasshell")?;
                }
                App | Menu("Файл") => {
                    if target == self.settings {
                        add(11, "О программе")?;
                        add(4, "Закрыть окно")?;
                    } else if normal {
                        add(3, "Новое окно")?;
                        add(4, "Закрыть окно")?;
                    } else {
                        add(5, "Открыть Проводник")?;
                    }
                }
                Menu("Правка") => {
                    edit = focused_edit(target);
                    if target == self.settings {
                        add(17, crate::locale::tr("Поиск"))?;
                    } else if edit.is_some() {
                        for (cmd, text) in [
                            (WM_UNDO, "Отменить"),
                            (WM_CUT, "Вырезать"),
                            (WM_COPY, "Копировать"),
                            (WM_PASTE, "Вставить"),
                        ] {
                            add(cmd as usize, text)?;
                        }
                    } else {
                        add(0, "Недоступно")?;
                    }
                }
                Menu("Вид" | "Окно") => {
                    if normal && style & WS_MAXIMIZEBOX.0 != 0 {
                        if IsZoomed(target).as_bool() {
                            add(6, "Восстановить")?;
                        } else {
                            add(7, "Развернуть")?;
                        }
                    }
                    if item == Menu("Вид") {
                        add(8, "Параметры дисплея")?;
                    } else {
                        if (normal || target == self.settings) && style & WS_MINIMIZEBOX.0 != 0 {
                            add(9, "Свернуть")?;
                        }
                        windows = apps::running()?;
                        for (i, app) in windows.iter().enumerate() {
                            add(10 + i, app.name())?;
                        }
                        if GetMenuItemCount(Some(*popup)) == 0 {
                            add(0, "Нет окон")?;
                        }
                    }
                }
                Language => {
                    layouts.resize(GetKeyboardLayoutList(None).max(0) as usize, HKL::default());
                    let count = GetKeyboardLayoutList(Some(&mut layouts));
                    layouts.truncate(count.max(0) as usize);
                    for (i, &layout) in layouts.iter().enumerate() {
                        add(i + 10, &language(layout))?;
                        if layout == GetKeyboardLayout(GetWindowThreadProcessId(target, None)) {
                            CheckMenuItem(*popup, (i + 10) as u32, MF_CHECKED.0);
                        }
                    }
                    add(1, "Параметры языка")?;
                }
                _ => return Ok(()),
            }
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = crate::flyout::track(
                gpu,
                self.hwnd,
                *popup,
                POINT {
                    x: self.area.x + (left * self.scale) as i32,
                    y: self.area.y + self.area.h,
                },
                self.scale,
                if item == Logo {
                    crate::flyout::Kind::System
                } else {
                    crate::flyout::Kind::App
                },
            )?;
            if GetForegroundWindow() == self.hwnd && IsWindow(Some(target)).as_bool() {
                let _ = SetForegroundWindow(target);
            }
            if cmd == 0 {
                return Ok(());
            }
            if item != Logo
                && (!IsWindow(Some(target)).as_bool() || GetForegroundWindow() != target)
            {
                return Ok(());
            }
            let system = |action: u32| {
                PostMessageW(
                    Some(target),
                    WM_SYSCOMMAND,
                    WPARAM(action as usize),
                    LPARAM(0),
                )
            };
            match cmd {
                17 if target == self.settings && item == Menu("Правка") => {
                    PostMessageW(Some(target), crate::settings::FIND, WPARAM(0), LPARAM(0))
                }
                4 if target == self.settings => {
                    PostMessageW(Some(target), WM_CLOSE, WPARAM(0), LPARAM(0))
                }
                11 if target == self.settings && matches!(item, App | Menu("Файл")) => {
                    PostMessageW(Some(self.hwnd), crate::settings::OPEN, WPARAM(1), LPARAM(0))
                }
                10 | 11 if item == Logo => PostMessageW(
                    Some(self.hwnd),
                    crate::settings::OPEN,
                    WPARAM(usize::from(cmd == 11)),
                    LPARAM(0),
                ),
                12 if item == Logo => apps::open("ms-windows-store://home"),
                13 if item == Logo => apps::open("shell:recent"),
                14 if item == Logo => apps::open("taskmgr.exe"),
                15 if item == Logo => {
                    let shell: IShellDispatch = CoCreateInstance(&Shell, None, CLSCTX_ALL)?;
                    shell.ShutdownWindows()
                }
                16 if item == Logo => windows::Win32::System::Shutdown::LockWorkStation(),
                1 => apps::open(if item == Language {
                    "ms-settings:regionlanguage"
                } else {
                    "ms-settings:"
                }),
                2 => {
                    PostQuitMessage(0);
                    Ok(())
                }
                3 => apps::open(&self.app.as_ref().unwrap().launch),
                4 => system(SC_CLOSE),
                5 => apps::open("explorer.exe"),
                6 => system(SC_RESTORE),
                7 => system(SC_MAXIMIZE),
                8 => apps::open("ms-settings:display"),
                9 => system(SC_MINIMIZE),
                _ if let Some(edit) = edit
                    && focused_edit(target) == Some(edit) =>
                {
                    PostMessageW(Some(edit), cmd as u32, WPARAM(0), LPARAM(0))
                }
                _ if let Some(layout) = layouts.get(cmd - 10) => PostMessageW(
                    Some(target),
                    WM_INPUTLANGCHANGEREQUEST,
                    WPARAM(0),
                    LPARAM(layout.0 as isize),
                ),
                _ if let Some(app) = windows.get(cmd - 10) => app.activate(),
                _ => Ok(()),
            }
        }
    }
}

mod paint;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appbar_respects_the_shells_insets() {
        let rc = top_edge(
            RECT {
                left: 60,
                top: 20,
                right: 1920,
                bottom: 32,
            },
            32,
        );
        assert_eq!((rc.left, rc.top, rc.right, rc.bottom), (60, 20, 1920, 52));
    }

    #[test]
    fn uses_the_apps_actual_menu_accelerator() {
        assert_eq!(native_key("Файл", "&File"), Some('F'));
        assert_eq!(native_key("Правка", "Пр&авка"), Some('а'));
        assert_eq!(native_key("Вид", "&Présentation"), Some('P'));
        assert_eq!(native_key("Окно", "&Window"), Some('W'));
        assert_eq!(native_key("Вид", "&View Source"), None);
        assert_eq!(native_key("Вид", "View"), None);
        assert_eq!(native_key("Файл", "&&File"), None);
    }

    #[test]
    #[ignore = "requires a Windows desktop"]
    fn forwards_enabled_headings_to_the_native_window() -> Result<()> {
        unsafe {
            let menu = CreateMenu()?;
            for (i, name) in [w!("&File"), w!("&Edit"), w!("&View"), w!("&Window")]
                .iter()
                .enumerate()
            {
                let sub = CreatePopupMenu()?;
                AppendMenuW(sub, MF_STRING, i + 1, w!("Test"))?;
                AppendMenuW(menu, MF_POPUP, sub.0 as usize, *name)?;
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Menu test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                400,
                200,
                None,
                Some(menu),
                None,
                None,
            )?;
            for (heading, key) in [("Файл", 'F'), ("Правка", 'E'), ("Вид", 'V'), ("Окно", 'W')]
            {
                assert!(native_menu(hwnd, heading)?);
                let mut msg = MSG::default();
                assert!(
                    PeekMessageW(
                        &mut msg,
                        Some(hwnd),
                        WM_SYSCOMMAND,
                        WM_SYSCOMMAND,
                        PM_REMOVE
                    )
                    .as_bool()
                );
                assert_eq!(
                    (msg.wParam.0, msg.lParam.0),
                    (SC_KEYMENU as usize, key as isize)
                );
            }
            assert_ne!(EnableMenuItem(menu, 0, MF_BYPOSITION | MF_GRAYED).0, -1);
            assert!(!native_menu(hwnd, "Файл")?);
            DestroyWindow(hwnd)
        }
    }

    #[test]
    fn requires_an_open_device_usage_interval() {
        assert!(in_use(Some(42), Some(0)));
        assert!(!in_use(None, Some(0)));
        assert!(!in_use(Some(0), Some(0)));
        assert!(!in_use(Some(42), None));
        assert!(!in_use(Some(42), Some(50)));
    }
}
