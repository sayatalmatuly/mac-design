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
const NOTIFICATIONS: usize = 6;
const AIRPODS: usize = 9;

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
            let surface = r.panel(self.hwnd, area, self.scale)?;
            if !self.open && self.p.reopen {
                self.open = true;
                self.save();
            }
            self.open = true;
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
                WM_KEYDOWN if msg.wParam.0 == 27 => {
                    PostMessageW(Some(self.hwnd), CLOSE, WPARAM(0), LPARAM(0))?;
                    return Ok(false);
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
                    self.focus = (10..222).contains(&x) && (57..85).contains(&y);
                    if (14..38).contains(&y) && (15..80).contains(&x) {
                        if x < 37 {
                            PostMessageW(Some(self.hwnd), CLOSE, WPARAM(0), LPARAM(0))?;
                        } else if x < 60 {
                            let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                        } else {
                            self.zoom = !self.zoom;
                            PostMessageW(Some(main), WM_APP + 1, WPARAM(0), LPARAM(0))?;
                        }
                        return Ok(false);
                    } else if (8..45).contains(&y) && (240..314).contains(&x) {
                        if x < 277 {
                            self.nav.back()
                        } else {
                            self.nav.forward()
                        }
                    } else if (10..222).contains(&x) {
                        if let Some((i, _)) = self
                            .pages()
                            .into_iter()
                            .find(|(_, top)| (*top..*top + 32).contains(&y))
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
            "version" => return Ok(()),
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
            let big = font(w!("Segoe Fluent Icons"), 34., normal, center)?;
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
            let white = 0xeeeeef;
            let icon = |i: usize, x, y, size| {
                pill(
                    x,
                    y,
                    size,
                    size,
                    size * 0.26,
                    [
                        0x95959e, 0x111111, 0x111111, 0x92929a, 0x92929a, 0xff9100, 0xff3848,
                        0x388bfb, 0x93939a, 0x101014,
                    ][i],
                );
                text(
                    [
                        "\u{e713}", "\u{e790}", "\u{e7f4}", "\u{e9e9}", "\u{e721}", "\u{e720}",
                        "\u{ea8f}", "\u{e72d}", "\u{e946}", "\u{e7f6}",
                    ][i],
                    x,
                    y,
                    size,
                    size,
                    if size > 25. { &big } else { &glyph },
                    0xffffff,
                )
            };
            let headphones = (self.nav.page == AIRPODS).then(airpods);
            rt.BeginDraw();
            rt.Clear(None);
            brush.SetOpacity(0.80);
            pill(0., 0., 740., 621., 16., 0x161616);
            brush.SetOpacity(1.);
            pill(232., 0., 508., 621., 16., 0x272727);
            pill(232., 0., 16., 621., 0., 0x272727);
            for (i, c) in [0xff655e, 0xffbd39, 0x6bd34b].into_iter().enumerate() {
                pill(19. + 23. * i as f32, 19., 14., 14., 7., c);
            }
            pill(
                10.,
                57.,
                212.,
                28.,
                14.,
                if self.focus { 0x515151 } else { 0x373737 },
            );
            text("\u{e721}", 15., 57., 24., 28., &glyph, 0xaaaaaa);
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
                if self.focus { white } else { 0xaaaaaa },
            );
            let page = self.nav.page;
            let list = self.pages();
            if list.is_empty() {
                text(tr("Нет совпадений"), 20., 96., 190., 32., &body, white);
            }
            for (i, y) in list {
                let y = y as f32;
                if i == page {
                    pill(10., y, 212., 32., 8., 0x484848);
                }
                icon(i, 19., y + 6., 20.);
                text(tr(NAMES[i]), 46., y, 174., 32., &body, white);
            }
            pill(240., 8., 73., 36., 18., 0x424242);
            pill(276., 17., 1., 18., 0., 0x646464);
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
                    if disabled { 0x828282 } else { white },
                );
            }
            pill(252., 64., 468., 147., 13., 0x2e2e2e);
            icon(page, 462., 90., 48.);
            text(tr(NAMES[page]), 259., 147., 454., 31., &title, white);
            text(tr(DESC[page]), 256., 175., 460., 18., &hint, 0xbababa);
            if let Some(name) = headphones {
                let status = match &name {
                    Ok(Some(n)) => n.as_str(),
                    Ok(None) => tr("Не обнаружены"),
                    Err(_) => tr("Недоступно"),
                };
                text(status, 258., 336., 456., 28., &hint, 0xbababa);
                pill(252., 392., 468., 155., 14., 0x2e2e2e);
                if let Some((model, levels)) = self.reading {
                    text(
                        &format!("{} · {model}", tr("Рядом по BLE")),
                        258.,
                        402.,
                        456.,
                        26.,
                        &hint,
                        white,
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
                        text(tr(label), x, 435., 148., 24., &hint, 0xbababa);
                        text(&value, x, 460., 148., 32., &title, white);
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
                    text(tr("Заряд AirPods"), 258., 425., 456., 36., &title, white);
                    text(tr(self.ble_status), 258., 466., 456., 28., &hint, 0xbababa);
                }
            }
            let rows = ROWS[page];
            pill(252., 221., 468., 37. * rows.len() as f32, 13., 0x2e2e2e);
            for (i, &(label, id)) in rows.iter().enumerate() {
                let y = 221. + 37. * i as f32;
                if i > 0 {
                    pill(262., y, 448., 1., 0., 0x3c3c3c);
                }
                text(tr(label), 262., y, 372., 37., &body, white);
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
                        y + 11.,
                        36.,
                        16.,
                        8.,
                        if on { 0x0086ff } else { 0x636366 },
                    );
                    pill(if on { 688. } else { 676. }, y + 13., 20., 12., 6., white);
                } else {
                    text(
                        match id {
                            "lang" => LANGUAGES[self.p.language],
                            "version" => env!("CARGO_PKG_VERSION"),
                            "center" => "Win + N",
                            "refresh" => "↻",
                            "run" => tr("Недоступно"),
                            _ => "↗",
                        },
                        580.,
                        y,
                        124.,
                        37.,
                        &right,
                        white,
                    );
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
                        white,
                    );
                    if !groups.is_empty() {
                        pill(252., 381., 468., 37. * groups.len() as f32, 13., 0x2e2e2e);
                    }
                    for (i, (app, count)) in groups.iter().enumerate() {
                        let y = 381. + 37. * i as f32;
                        text(app, 262., y, 368., 37., &body, white);
                        text(&count.to_string(), 636., y, 68., 37., &right, 0x89caff);
                    }
                } else {
                    text(
                        tr("Сводка недоступна. Проверьте запуск из пакета и доступ."),
                        256.,
                        392.,
                        460.,
                        30.,
                        &hint,
                        0xbababa,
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
                360.,
                460.,
                30.,
                &hint,
                0xff928a,
            );
            rt.EndDraw(None, None)?;
            if snap && std::env::args().any(|a| a == "--snapshot") {
                r.snapshot_surface(s, w!("target/settings.png"))?;
            }
            s.present()
        }
    }
}
const ROWS: [&[(&str, &str)]; 10] = [
    &[
        ("Язык", "lang"),
        ("Открывать при запуске Windows", "run"),
        ("Снова открывать окно настроек при входе", "resume"),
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
    &[("Версия", "version"), ("Папка настроек", "folder")],
    &[
        ("Bluetooth", "ms-settings:bluetooth"),
        ("Аудиовыход Windows", "ms-settings:sound"),
        ("Повторить поиск BLE", "refresh"),
    ],
];
const DESC: [&str; 10] = [
    "Управление автозапуском и основными параметрами Dock.",
    "Режим стекла и оформление Windows.",
    "Поведение Dock и фон рабочего стола.",
    "Видимость дополнительных значков.",
    "Горячая клавиша и параметры поиска.",
    "Выберите поле ввода и нажмите Win+H.",
    "Управление уведомлениями Windows.",
    "Обмен файлами с устройствами поблизости.",
    "Оболочка для Windows 11.",
    "Подключение наушников и выбор аудиовыхода.",
];
