mod battery;
mod model;
use crate::{dock::fill, locale::tr, render::Surface, *};
use model::*;
use std::path::PathBuf;
use windows::{
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
        System::Registry::*,
        UI::Input::KeyboardAndMouse::*,
    },
    core::{Owned, PCWSTR},
};
pub const OPEN: u32 = WM_APP + 12;
const CLOSE: u32 = OPEN + 1;
pub const FIND: u32 = OPEN + 2;
pub const RESIZE: u32 = OPEN + 3;
const NOTIFICATIONS: usize = 6;
const AIRPODS: usize = 9;
const ABOUT: usize = 8;
const WALLPAPER: usize = 16;
const TIDE: &[u8] = include_bytes!("../assets/Tide.png");

fn tide_preview(rt: &ID2D1RenderTarget) -> Result<ID2D1Bitmap> {
    use windows::Win32::Graphics::Imaging::*;
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(TIDE)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            &decoder.GetFrame(0)?,
            800,
            450,
            WICBitmapInterpolationModeLinear,
        )?;
        let converted = wic.CreateFormatConverter()?;
        converted.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        rt.CreateBitmapFromWicBitmap(&converted, None)
    }
}

fn device_info(id: &str) -> Option<String> {
    use windows::Win32::{Storage::FileSystem::GetDiskFreeSpaceExW, System::SystemInformation::*};
    unsafe {
        match id {
            "ram" => {
                let mut kb = 0;
                GetPhysicallyInstalledSystemMemory(&mut kb).ok()?;
                Some(format!("{:.0} GB", kb as f64 / 1048576.))
            }
            "resolution" => Some(format!(
                "{} × {}",
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN)
            )),
            "storage" => {
                let mut path = [0; 260];
                let len = GetWindowsDirectoryW(Some(&mut path)) as usize;
                if len == 0 || len >= path.len() {
                    return None;
                }
                let (mut free, mut total) = (0, 0);
                GetDiskFreeSpaceExW(
                    PCWSTR(path.as_ptr()),
                    Some(&mut free),
                    Some(&mut total),
                    None,
                )
                .ok()?;
                Some(format!(
                    "{} / {} GB",
                    free / 1_000_000_000,
                    total / 1_000_000_000
                ))
            }
            _ => None,
        }
    }
}

fn notifications() -> Result<Summary> {
    use windows::UI::Notifications::{Management::*, NotificationKinds};
    let listener = UserNotificationListener::Current()?;
    if listener.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
        return Err(Error::from_hresult(E_ACCESSDENIED));
    }
    let items = listener
        .GetNotificationsAsync(NotificationKinds::Toast)?
        .join()?;
    Ok(group_notifications(items.into_iter().map(|item| {
        item.AppInfo()
            .and_then(|app| app.DisplayInfo())
            .and_then(|info| info.DisplayName())
            .map(|name| name.to_string_lossy())
            .unwrap_or_else(|_| tr("Другие").into())
    })))
}
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
fn airpods() -> Result<Option<String>> {
    use windows::Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::*,
        System::Com::StructuredStorage::{PropVariantClear, PropVariantToString},
    };
    unsafe {
        let audio: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let outputs = audio.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..outputs.GetCount()? {
            let store = outputs.Item(i)?.OpenPropertyStore(STGM_READ)?;
            let mut value = store.GetValue(&PKEY_Device_FriendlyName)?;
            let mut buf = [0; 512];
            let result = PropVariantToString(&value, &mut buf);
            PropVariantClear(&mut value)?;
            result?;
            let name = String::from_utf16_lossy(
                &buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())],
            );
            if name.to_ascii_lowercase().contains("airpods") {
                return Ok(Some(name));
            }
        }
        Ok(None)
    }
}

fn startup(change: bool) -> Result<bool> {
    unsafe {
        let mut key = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN,
            None,
            if change {
                KEY_QUERY_VALUE | KEY_SET_VALUE
            } else {
                KEY_QUERY_VALUE
            },
            &mut key,
        )
        .ok()?;
        let key = Owned::new(key);
        let name = w!("glasshell");
        let status = RegQueryValueExW(*key, name, None, None, None, None);
        if status != ERROR_FILE_NOT_FOUND {
            status.ok()?;
        }
        let enabled = status == ERROR_SUCCESS;
        if !change {
            return Ok(enabled);
        }
        if enabled {
            RegDeleteValueW(*key, name).ok()?;
        } else {
            let command = format!("\"{}\" --dock\0", std::env::current_exe()?.display());
            let bytes: Vec<_> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
            RegSetValueExW(*key, name, None, REG_SZ, Some(&bytes)).ok()?;
        }
        Ok(!enabled)
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_CLOSE {
            let _ = PostMessageW(Some(hwnd), CLOSE, w, l);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}
pub struct Settings {
    pub hwnd: HWND,
    pub hotkey: bool,
    pub p: Prefs,
    pub open: bool,
    pub changed: bool,
    path: PathBuf,
    nav: Navigation,
    query: String,
    focus: bool,
    lights: bool,
    scale: f32,
    zoom: bool,
    error: &'static str,
    summary: Option<Summary>,
    scan: Option<battery::Scan>,
    reading: Option<battery::Reading>,
    ble_status: &'static str,
}
impl Drop for Settings {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
impl Settings {
    pub fn new(instance: HINSTANCE, main: HWND, enabled: bool) -> Result<Self> {
        let path = PathBuf::from(
            std::env::var_os("LOCALAPPDATA").ok_or_else(|| Error::new(E_FAIL, "LOCALAPPDATA"))?,
        )
        .join("glasshell/settings.ini");
        let p = match std::fs::read_to_string(&path) {
            Ok(s) => Prefs::parse(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Prefs::default(),
            Err(e) => return Err(e.into()),
        };
        locale::set(p.language);
        let hwnd = if enabled {
            unsafe {
                let class = w!("glasshell.settings");
                if RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(proc),
                    hCursor: LoadCursorW(None, IDC_ARROW)?,
                    ..Default::default()
                }) == 0
                {
                    return Err(Error::from_thread());
                }
                CreateWindowExW(
                    WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                    class,
                    w!("glasshell"),
                    WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    Some(instance),
                    None,
                )?
            }
        } else {
            HWND::default()
        };
        Ok(Self {
            hwnd,
            p,
            path,
            hotkey: enabled && !p.no_hotkey && search::register(main),
            open: enabled && (p.resume.is_some() || std::env::args().any(|s| s == "--settings")),
            changed: false,
            nav: Navigation {
                page: p.resume.unwrap_or(0),
                ..Default::default()
            },
            query: String::new(),
            focus: false,
            lights: false,
            scale: 1.,
            zoom: false,
            error: "",
            summary: None,
            scan: None,
            reading: None,
            ble_status: "",
        })
    }
    pub fn visibility(&self, on: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
    pub fn raise(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }
    pub fn save(&mut self) {
        self.p.resume = (self.open && self.p.reopen).then_some(self.nav.page);
        if let Err(e) = self.p.save(&self.path) {
            eprintln!("{e}");
            self.error = "Не удалось применить настройку";
        }
    }
    pub fn show(&mut self, r: &Renderer, live: bool) -> Result<Surface> {
        unsafe {
            let sw = GetSystemMetrics(SM_CXSCREEN);
            let sh = GetSystemMetrics(SM_CYSCREEN);
            let max = (sw as f32 / 740.).min((sh - 80) as f32 / 621.);
            self.scale = if self.zoom {
                max
            } else {
                max.min(GetDpiForWindow(self.hwnd) as f32 / 96.)
            };
            let w = (740. * self.scale).round() as i32;
            let h = (621. * self.scale).round() as i32;
            let area = Area {
                x: (sw - w) / 2,
                y: (sh - h) / 2,
                w,
                h,
            };
            SetWindowPos(
                self.hwnd,
                None,
                area.x,
                area.y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            let surface = r.gpu.panel(self.hwnd, area, self.scale)?;
            if !self.open && self.p.reopen {
                self.open = true;
                self.save();
            }
            self.open = true;
            self.lights = false;
            self.refresh_page();
            self.paint(&surface, r, live, true)?;
            self.raise();
            println!("Settings ready: {w}x{h}");
            Ok(surface)
        }
    }
    pub fn poll_battery(&mut self) -> bool {
        let Some(scan) = &self.scan else { return false };
        match scan.poll() {
            Ok((reading, done)) => {
                if !done && self.reading == reading {
                    return false;
                }
                self.reading = reading;
                if done {
                    self.scan = None;
                    self.ble_status = "Сигнал AirPods не найден";
                }
            }
            Err(_) => {
                self.scan = None;
                self.ble_status = "Bluetooth LE недоступен";
            }
        }
        true
    }
    pub fn about(&mut self) {
        self.query.clear();
        self.focus = false;
        self.nav.visit(ABOUT);
        self.refresh_page();
    }
    fn refresh_page(&mut self) {
        self.scan = None;
        self.reading = None;
        if self.nav.page == AIRPODS {
            self.scan = battery::Scan::start().ok();
            self.ble_status = if self.scan.is_some() {
                "Поиск 20 с · Откройте кейс рядом с ПК"
            } else {
                "Bluetooth LE недоступен"
            };
        }
        self.summary = if self.nav.page == NOTIFICATIONS {
            notifications().ok()
        } else {
            None
        };
    }
    fn pages(&self) -> Vec<(usize, i32)> {
        pages(&self.query, |i| tr(NAMES[i]))
    }
    pub fn message(
        &mut self,
        msg: &MSG,
        surface: &Surface,
        r: &mut Renderer,
        live: &mut bool,
        main: HWND,
    ) -> Result<bool> {
        unsafe {
            let x = (msg.lParam.0 as i16 as f32 / self.scale) as i32;
            let y = ((msg.lParam.0 >> 16) as i16 as f32 / self.scale) as i32;
            let old = self.nav.page;
            match msg.message {
                CLOSE | WM_CLOSE => {
                    self.visibility(false);
                    self.open = false;
                    self.summary = None;
                    self.scan = None;
                    self.reading = None;
                    if self.p.reopen {
                        self.save();
                    }
                    println!("Settings closed");
                    return Ok(true);
                }
                FIND => self.focus = true,
                WM_KEYDOWN if msg.wParam.0 == 27 => {
                    PostMessageW(Some(self.hwnd), CLOSE, WPARAM(0), LPARAM(0))?;
                    return Ok(false);
                }
                WM_KEYDOWN
                    if msg.wParam.0 == VK_F.0 as usize && GetKeyState(VK_CONTROL.0 as i32) < 0 =>
                {
                    self.focus = true;
                }
                WM_KEYDOWN if matches!(VIRTUAL_KEY(msg.wParam.0 as u16), VK_UP | VK_DOWN) => {
                    let pages = self.pages();
                    let up = msg.wParam.0 == VK_UP.0 as usize;
                    let index = pages.iter().position(|p| p.0 == old).map_or(0, |n| {
                        if up {
                            n.saturating_sub(1)
                        } else {
                            (n + 1).min(pages.len() - 1)
                        }
                    });
                    if let Some((id, _)) = pages.get(index) {
                        self.nav.visit(*id);
                    }
                }
                WM_KEYDOWN if self.focus => {
                    let _ = TranslateMessage(msg);
                    return Ok(false);
                }
                WM_DEVICECHANGE if old == 9 => {}
                WM_CHAR if self.focus => match msg.wParam.0 {
                    8 => {
                        self.query.pop();
                    }
                    13 => {
                        if let Some(&(i, _)) = self.pages().first() {
                            self.nav.visit(i);
                        }
                    }
                    v => {
                        if let Some(c) = char::from_u32(v as u32)
                            && !c.is_control()
                            && self.query.len() < 96
                        {
                            self.query.push(c)
                        }
                    }
                },
                WM_MOUSEMOVE | WM_MOUSELEAVE => {
                    let lights = msg.message == WM_MOUSEMOVE
                        && (14..38).contains(&y)
                        && (15..80).contains(&x);
                    if lights == self.lights {
                        return Ok(false);
                    }
                    if lights {
                        TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            ..Default::default()
                        })?;
                    }
                    self.lights = lights;
                }
                WM_LBUTTONDOWN if y < 54 && !(12..82).contains(&x) && !(239..315).contains(&x) => {
                    SendMessageW(
                        self.hwnd,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(LPARAM(GetMessagePos() as isize)),
                    );
                    return Ok(false);
                }
                WM_LBUTTONUP => {
                    self.error = "";
                    self.focus = (16..224).contains(&x) && (59..86).contains(&y);
                    if (14..38).contains(&y) && (15..80).contains(&x) {
                        if x < 37 {
                            PostMessageW(Some(self.hwnd), CLOSE, WPARAM(0), LPARAM(0))?;
                        } else if x < 60 {
                            let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                        } else {
                            self.zoom = !self.zoom;
                            PostMessageW(Some(main), RESIZE, WPARAM(0), LPARAM(0))?;
                        }
                        return Ok(false);
                    } else if (8..45).contains(&y) && (240..314).contains(&x) {
                        if x < 277 {
                            self.nav.back()
                        } else {
                            self.nav.forward()
                        }
                    } else if (16..224).contains(&x) {
                        if let Some((i, _)) = self
                            .pages()
                            .into_iter()
                            .find(|(_, top)| (*top..*top + 28).contains(&y))
                        {
                            self.nav.visit(i);
                        }
                    } else if let Some(i) = row(x, y, ROWS[old].len())
                        && let Err(e) = self.apply(ROWS[old][i].1, r, live, main)
                    {
                        eprintln!("{e}");
                        self.error = "Не удалось применить настройку";
                    }
                }
                _ => {
                    DispatchMessageW(msg);
                    return Ok(false);
                }
            }
            if self.nav.page != old {
                self.refresh_page();
                if self.p.reopen {
                    self.save();
                }
            }
            self.paint(surface, r, *live, false)?;
            Ok(false)
        }
    }
    fn apply(&mut self, id: &str, r: &mut Renderer, live: &mut bool, main: HWND) -> Result<()> {
        match id {
            "lang" => {
                self.p.language = (self.p.language + 1) % 3;
                locale::set(self.p.language);
                self.query.clear();
                self.changed = true;
            }
            "run" => {
                startup(true)?;
                return Ok(());
            }
            "resume" => self.p.reopen = !self.p.reopen,
            "glass" => {
                *live = !*live;
                self.p.eco = !*live;
            }
            "hide" => {
                if let Some(d) = &mut r.dock {
                    d.auto_hide = !d.auto_hide;
                    if let Err(e) = d.save() {
                        d.auto_hide = !d.auto_hide;
                        return Err(e);
                    }
                }
                return Ok(());
            }
            "icons" => {
                self.p.collapsed = !self.p.collapsed;
                self.changed = true;
            }
            "previews" => self.p.previews = !self.p.previews,
            "volume" => {
                self.p.volume = !self.p.volume;
                self.changed = true;
            }
            "key" => {
                if self.hotkey {
                    unsafe {
                        UnregisterHotKey(Some(main), search::HOTKEY)?;
                    }
                    self.hotkey = false;
                } else if search::register(main) {
                    self.hotkey = true;
                } else {
                    self.error = "Alt+Space занят";
                    return Ok(());
                }
                self.p.no_hotkey = !self.hotkey;
            }
            "refresh" => {
                self.refresh_page();
                return Ok(());
            }
            "voice" | "center" => unsafe {
                let key = if id == "voice" { VK_H } else { VK_N };
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                for (key, flags) in [(VK_LWIN, 0), (key, 0), (key, 2), (VK_LWIN, 2)] {
                    keybd_event(key.0 as u8, 0, KEYBD_EVENT_FLAGS(flags), 0);
                }
                return Ok(());
            },
            "folder" => {
                std::fs::create_dir_all(self.path.parent().unwrap())?;
                return apps::open(&self.path.parent().unwrap().to_string_lossy());
            }
            "tide" => {
                use std::io::Write;
                use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
                let path = self.path.with_file_name("glasshell-Tide.png");
                std::fs::create_dir_all(path.parent().unwrap())?;
                match std::fs::File::create_new(&path) {
                    Ok(mut file) => file.write_all(TIDE)?,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::AlreadyExists
                            && std::fs::read(&path)? == TIDE => {}
                    Err(e) => return Err(e.into()),
                }
                unsafe {
                    let desktop: IDesktopWallpaper =
                        CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
                    desktop.SetWallpaper(None, &windows::core::HSTRING::from(path.as_os_str()))?;
                }
                return Ok(());
            }
            "about" => {
                self.nav.visit(ABOUT);
                return Ok(());
            }
            "version" | "ram" => return apps::open("ms-settings:about"),
            "resolution" => return apps::open("ms-settings:display"),
            "storage" => return apps::open("ms-settings:storagesense"),
            uri => return apps::open(uri),
        }
        self.save();
        Ok(())
    }

    pub fn paint(&self, s: &Surface, r: &Renderer, live: bool, snap: bool) -> Result<()> {
        unsafe {
            let rt = &s.text;
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |name: PCWSTR, size, weight, align| -> Result<IDWriteTextFormat> {
                let f = factory.CreateTextFormat(
                    name,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("ru-RU"),
                )?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetTextAlignment(align)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            let ui = w!("Segoe UI Variable");
            let normal = DWRITE_FONT_WEIGHT_NORMAL;
            let center = DWRITE_TEXT_ALIGNMENT_CENTER;
            let body = font(ui, 13., normal, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let right = font(ui, 13., normal, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let title = font(ui, 21., DWRITE_FONT_WEIGHT_BOLD, center)?;
            let hint = font(ui, 12., normal, center)?;
            let glyph = font(w!("Segoe Fluent Icons"), 14., normal, center)?;
            let header = font(
                ui,
                15.,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let section = font(
                ui,
                13.,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let brush = fill(rt, 0xffffff, 1.)?;
            let color = |c: u32| {
                brush.SetColor(&D2D1_COLOR_F {
                    r: (c >> 16) as f32 / 255.,
                    g: ((c >> 8) & 255) as f32 / 255.,
                    b: (c & 255) as f32 / 255.,
                    a: 1.,
                })
            };
            let rect = |x, y, w, h| D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            let pill = |x, y, w, h, a, c| {
                color(c);
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(x, y, w, h),
                        radiusX: a,
                        radiusY: a,
                    },
                    &brush,
                )
            };
            let text = |v: &str, x, y, w, h, f: &IDWriteTextFormat, c| {
                color(c);
                rt.DrawText(
                    &v.encode_utf16().collect::<Vec<_>>(),
                    f,
                    &rect(x, y, w, h),
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                )
            };
            let ink = 0x222429;
            let muted = 0x62666e;
            let white = 0xffffff;
            let icon = |i: usize, x, y, size| {
                pill(
                    x,
                    y,
                    size,
                    size,
                    size * 0.26,
                    [
                        0x95959e, 0x111111, 0x111111, 0x92929a, 0x92929a, 0xff9100, 0xff3848,
                        0x388bfb, 0x93939a, 0x101014, 0x087efa, 0x087efa, 0x087efa, 0x36c55b,
                        0x098aea, 0x1d8dfd, 0x30bced,
                    ][i],
                );
                text(
                    [
                        "\u{e713}", "\u{e790}", "\u{e7f4}", "\u{e9e9}", "\u{e721}", "\u{e720}",
                        "\u{ea8f}", "\u{e72d}", "\u{e946}", "\u{e7f6}", "\u{e701}", "\u{e702}",
                        "\u{e774}", "\u{e83f}", "\u{e776}", "\u{e7f4}", "\u{e91b}",
                    ][i],
                    x,
                    y,
                    size,
                    size,
                    &glyph,
                    0xffffff,
                )
            };
            let tide = (self.nav.page == WALLPAPER).then(|| tide_preview(rt));
            let headphones = (self.nav.page == AIRPODS).then(airpods);
            rt.BeginDraw();
            rt.Clear(None);
            brush.SetOpacity(0.93);
            pill(0., 0., 740., 621., 25., 0xfafcff);
            brush.SetOpacity(1.);
            pill(211., 0., 529., 621., 25., white);
            pill(211., 0., 22., 621., 0., white);
            for j in (1..=10).rev() {
                let spread = j as f32;
                brush.SetOpacity(0.012);
                pill(9., 9., 223. + spread, 605., 18., 0x1b3656);
            }
            brush.SetOpacity(0.86);
            pill(8., 8., 224., 605., 18., 0xe4f5ff);
            for i in 0..28 {
                brush.SetOpacity(0.038);
                let d = i as f32 * 10.;
                pill(8., 8. + d, 224., 605. - 2. * d, 18., 0xffffff);
            }
            brush.SetOpacity(1.);
            for (i, c) in [0xff5f57, 0xffbc2e, 0x28c840].into_iter().enumerate() {
                let x = 19. + 23. * i as f32;
                pill(x, 19., 14., 14., 7., c);
                if self.lights {
                    text(["×", "−", "+"][i], x, 18., 14., 14., &hint, 0x422925);
                }
            }
            pill(
                16.,
                59.,
                208.,
                27.,
                7.,
                if self.focus { 0x1684fc } else { 0xd7e2eb },
            );
            pill(17., 60., 206., 25., 6., white);
            text("\u{e721}", 19., 59., 23., 27., &glyph, muted);
            let input = if self.focus {
                format!("{}│", self.query)
            } else if self.query.is_empty() {
                tr("Поиск").into()
            } else {
                self.query.clone()
            };
            text(
                &input,
                41.,
                57.,
                173.,
                28.,
                &body,
                if self.query.is_empty() && !self.focus {
                    muted
                } else {
                    ink
                },
            );
            let page = self.nav.page;
            let list = self.pages();
            if list.is_empty() {
                text(tr("Нет совпадений"), 20., 96., 190., 28., &body, ink);
            }
            for (i, y) in list {
                let y = y as f32;
                if i == page {
                    pill(16., y, 208., 28., 7., 0x006de5);
                }
                icon(i, 22., y + 4., 20.);
                text(
                    tr(NAMES[i]),
                    48.,
                    y,
                    172.,
                    28.,
                    &body,
                    if i == page { white } else { ink },
                );
            }
            pill(239., 8., 75., 38., 19., 0xe9eaec);
            pill(240., 8., 73., 36., 18., 0xfafafb);
            pill(276., 17., 1., 18., 0., 0xe4e4e6);
            for (x, g, disabled) in [
                (240., "\u{e76b}", self.nav.previous.is_empty()),
                (277., "\u{e76c}", self.nav.next.is_empty()),
            ] {
                text(
                    g,
                    x,
                    8.,
                    36.,
                    36.,
                    &glyph,
                    if disabled { 0xbabcbe } else { ink },
                );
            }
            text(tr(NAMES[page]), 326., 7., 386., 38., &header, ink);
            pill(232., 51., 508., 1., 0., 0xe4e5e7);
            if let Some(name) = headphones {
                let status = match &name {
                    Ok(Some(n)) => n.as_str(),
                    Ok(None) => tr("Не обнаружены"),
                    Err(_) => tr("Недоступно"),
                };
                text(status, 258., 336., 456., 28., &hint, muted);
                pill(252., 392., 468., 155., 14., 0xf6f7f9);
                if let Some((model, levels)) = self.reading {
                    text(
                        &format!("{} · {model}", tr("Рядом по BLE")),
                        258.,
                        402.,
                        456.,
                        26.,
                        &hint,
                        ink,
                    );
                    for (i, label) in ["Левый", "Правый", "Кейс"].iter().enumerate()
                    {
                        let x = 260. + 152. * i as f32;
                        let level = levels[i];
                        let value = if level <= 10 {
                            format!("{}%", level * 10)
                        } else {
                            "—".into()
                        };
                        text(tr(label), x, 435., 148., 24., &hint, muted);
                        text(&value, x, 460., 148., 32., &title, ink);
                        pill(x + 24., 507., 100., 6., 3., 0x48484a);
                        if (1..=10).contains(&level) {
                            pill(
                                x + 24.,
                                507.,
                                level as f32 * 10.,
                                6.,
                                3.,
                                if level <= 2 { 0xff655e } else { 0x48d878 },
                            );
                        }
                    }
                } else {
                    text(tr("Заряд AirPods"), 258., 425., 456., 36., &title, ink);
                    text(tr(self.ble_status), 258., 466., 456., 28., &hint, muted);
                }
            }
            let rows = ROWS[page];
            let height = ROW_HEIGHT as f32;
            for (i, &(label, id)) in rows.iter().enumerate() {
                let y = row_top(i) as f32;
                if i % 3 == 0 {
                    let caption = match (page, i) {
                        (WALLPAPER, 3) => "glasshell",
                        (ABOUT, 0) => "Система",
                        (ABOUT, 3) => "Экран",
                        (ABOUT, 6) => "Память",
                        (0, 0) => "glasshell",
                        (0, 3) => "Система",
                        (0, 6) => "Приложения и хранилище",
                        (_, 0) => NAMES[page],
                        _ => "Дополнительно",
                    };
                    text(tr(caption), 262., y - 32., 445., 29., &section, ink);
                    let h = height * (rows.len() - i).min(3) as f32;
                    pill(252., y, 468., h, 13., 0xececee);
                    pill(253., y + 1., 466., h - 2., 12., 0xf9f9fa);
                } else {
                    pill(262., y, 448., 1., 0., 0xe6e6e8);
                }
                let symbol = match id {
                    "version" => Some(("\u{e946}", 0x767a87)),
                    "resolution" => Some(("\u{e7f4}", 0x138beb)),
                    "storage" => Some(("\u{eda2}", 0x727780)),
                    _ => None,
                };
                if let Some((glyph_code, accent)) = symbol {
                    pill(264., y + 12., 22., 22., 6., accent);
                    text(glyph_code, 264., y + 12., 22., 22., &glyph, white);
                }
                let offset = if symbol.is_some() { 30. } else { 0. };
                text(
                    tr(label),
                    264. + offset,
                    y,
                    374. - offset,
                    height,
                    &body,
                    ink,
                );
                let toggle = match id {
                    "run" => startup(false).ok(),
                    "resume" => Some(self.p.reopen),
                    "glass" => Some(live),
                    "icons" => Some(self.p.collapsed),
                    "volume" => Some(self.p.volume),
                    "previews" => Some(self.p.previews),
                    "hide" => r.dock.as_ref().map(|d| d.auto_hide),
                    "key" => Some(self.hotkey),
                    _ => None,
                };
                if let Some(on) = toggle {
                    pill(
                        674.,
                        y + 13.,
                        34.,
                        20.,
                        10.,
                        if on { 0x007aff } else { 0xc8c9cd },
                    );
                    pill(if on { 690. } else { 676. }, y + 15., 16., 16., 8., white);
                } else {
                    let value;
                    let detail = match id {
                        "lang" => LANGUAGES[self.p.language],
                        "version" => env!("CARGO_PKG_VERSION"),
                        "ram" | "resolution" | "storage" => {
                            value = device_info(id);
                            value.as_deref().unwrap_or(tr("Недоступно"))
                        }
                        "center" => "Win + N",
                        "voice" => "Win + H",
                        "run" => tr("Недоступно"),
                        _ => "",
                    };
                    text(detail, 518., y, 166., height, &right, muted);
                    text(
                        match id {
                            "refresh" => "\u{e72c}",
                            "lang" => "\u{e70d}",
                            _ => "\u{e76c}",
                        },
                        688.,
                        y,
                        24.,
                        height,
                        &glyph,
                        muted,
                    );
                }
            }
            if let Some(preview) = tide {
                match preview {
                    Ok(bitmap) => {
                        pill(283., 359., 406., 231., 8., 0xd1d6dc);
                        rt.DrawBitmap(
                            &bitmap,
                            Some(&rect(286., 362., 400., 225.)),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    Err(_) => text(tr("Недоступно"), 252., 400., 468., 32., &hint, muted),
                }
            }
            if page == NOTIFICATIONS {
                if let Some((total, groups)) = &self.summary {
                    text(
                        &format!("{} · {total}", tr("Всего уведомлений")),
                        262.,
                        344.,
                        430.,
                        32.,
                        &body,
                        ink,
                    );
                    if !groups.is_empty() {
                        pill(252., 381., 468., 37. * groups.len() as f32, 13., 0xf6f7f9);
                    }
                    for (i, (app, count)) in groups.iter().enumerate() {
                        let y = 381. + 37. * i as f32;
                        text(app, 262., y, 368., 37., &body, ink);
                        text(&count.to_string(), 636., y, 68., 37., &right, 0x0066ce);
                    }
                } else {
                    text(
                        tr("Сводка недоступна. Проверьте запуск из пакета и доступ."),
                        256.,
                        392.,
                        460.,
                        30.,
                        &hint,
                        muted,
                    );
                }
            }
            text(
                tr(
                    if self.error.is_empty()
                        && page == 1
                        && !live
                        && !self.p.eco
                        && !std::env::args().any(|a| a == "--dock-eco")
                    {
                        "Режим Live недоступен"
                    } else {
                        self.error
                    },
                ),
                256.,
                589.,
                460.,
                30.,
                &hint,
                0xc03c24,
            );
            rt.EndDraw(None, None)?;
            if snap && std::env::args().any(|a| a == "--snapshot") {
                r.snapshot_surface(s, w!("target/settings.png"))?;
            }
            s.present()
        }
    }
}
const ROWS: [&[(&str, &str)]; NAMES.len()] = [
    &[
        ("Язык", "lang"),
        ("Открывать при запуске Windows", "run"),
        ("Снова открывать окно настроек при входе", "resume"),
        ("О программе", "about"),
        ("Центр обновления Windows", "ms-settings:windowsupdate"),
        ("Дата и время", "ms-settings:dateandtime"),
        ("Установленные приложения", "ms-settings:appsfeatures"),
        ("Память", "ms-settings:storagesense"),
    ],
    &[
        ("Живое стекло", "glass"),
        ("Цвета Windows", "ms-settings:personalization-colors"),
        ("Контрастные темы", "ms-settings:easeofaccess-highcontrast"),
    ],
    &[
        ("Скрывать Dock автоматически", "hide"),
        ("Превью окна при наведении", "previews"),
        ("Рабочий стол", "ms-settings:personalization-background"),
    ],
    &[
        ("Скрывать дополнительные значки", "icons"),
        ("Показывать громкость в процентах", "volume"),
        ("Раскладки клавиатуры", "ms-settings:regionlanguage"),
    ],
    &[
        ("Поиск по Alt+Space", "key"),
        ("Разрешения поиска", "ms-settings:search-permissions"),
    ],
    &[
        ("Запустить диктовку", "voice"),
        ("Доступ к микрофону", "ms-settings:privacy-microphone"),
        ("Распознавание речи", "ms-settings:speech"),
    ],
    &[
        ("Центр уведомлений", "center"),
        ("Уведомления Windows", "ms-settings:notifications"),
        ("Обновить сводку", "refresh"),
    ],
    &[
        ("Обмен с устройствами", "ms-settings:crossdevice"),
        ("Связь с телефоном", "ms-settings:mobile-devices"),
    ],
    &[
        ("glasshell", "version"),
        ("Оперативная память", "ram"),
        ("Сведения о системе", "ms-settings:about"),
        ("Основной дисплей", "resolution"),
        ("Параметры дисплея", "ms-settings:display"),
        ("Параметры графики", "ms-settings:display-advancedgraphics"),
        ("Свободно на системном диске", "storage"),
        ("Папка настроек", "folder"),
    ],
    &[
        ("Bluetooth", "ms-settings:bluetooth"),
        ("Аудиовыход Windows", "ms-settings:sound"),
        ("Повторить поиск BLE", "refresh"),
    ],
    &[
        ("Wi-Fi", "ms-settings:network-wifi"),
        ("Известные сети", "ms-settings:network-wifisettings"),
        ("Мобильный хот-спот", "ms-settings:network-mobilehotspot"),
    ],
    &[
        ("Bluetooth и устройства", "ms-settings:bluetooth"),
        ("Звук", "ms-settings:sound"),
        ("Принтеры и сканеры", "ms-settings:printers"),
    ],
    &[
        ("Сеть и Интернет", "ms-settings:network-status"),
        ("Ethernet", "ms-settings:network-ethernet"),
        ("VPN", "ms-settings:network-vpn"),
        ("Прокси", "ms-settings:network-proxy"),
    ],
    &[
        ("Питание и батарея", "ms-settings:powersleep"),
        ("Экономия заряда", "ms-settings:batterysaver"),
    ],
    &[
        ("Размер текста", "ms-settings:easeofaccess-display"),
        ("Экранная лупа", "ms-settings:easeofaccess-magnifier"),
        ("Контрастные темы", "ms-settings:easeofaccess-highcontrast"),
        ("Клавиатура", "ms-settings:easeofaccess-keyboard"),
    ],
    &[
        ("Основной дисплей", "resolution"),
        ("Параметры дисплея", "ms-settings:display"),
        ("Параметры графики", "ms-settings:display-advancedgraphics"),
        ("Многозадачность", "ms-settings:multitasking"),
    ],
    &[
        (
            "Фон рабочего стола",
            "ms-settings:personalization-background",
        ),
        ("Цвета", "ms-settings:personalization-colors"),
        ("Экран блокировки", "ms-settings:lockscreen"),
        ("Установить обои Tide", "tide"),
    ],
];

#[test]
fn every_settings_row_fits_and_has_a_click_target() {
    for rows in ROWS {
        for (i, &(label, id)) in rows.iter().enumerate() {
            assert!(!label.is_empty() && !id.is_empty() && !label.contains("??"));
            assert!(row_top(i) + ROW_HEIGHT <= 585);
            assert_eq!(row(690, row_top(i) + ROW_HEIGHT / 2, rows.len()), Some(i));
        }
    }
}
