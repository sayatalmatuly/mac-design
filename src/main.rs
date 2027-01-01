#![windows_subsystem = "windows"]

mod apps;
mod capture;
mod controls;
mod dock;
mod flyout;
mod geometry;
mod locale;
mod menubar;
mod render;
mod search;
mod settings;
mod taskbar;

use capture::Capture;
use geometry::Area;
use render::{Panel, Renderer};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, LibraryLoader::*},
        UI::{
            Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE},
            HiDpi::*,
            Input::KeyboardAndMouse::{TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, PWSTR, Result, w},
};

unsafe extern "system" fn window(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_CLOSE | WM_RBUTTONUP => {
                let _ = EndMenu();
                PostQuitMessage(0);
            }
            // TrackPopupMenu dispatches timers here while the session loop is suspended.
            WM_TIMER if w.0 == 1 && !taskbar::watching().unwrap_or(false) => {
                let _ = EndMenu();
            }
            WM_LBUTTONUP => {
                let _ = PostMessageW(Some(hwnd), WM_APP, w, l);
            }
            WM_SETTINGCHANGE if w.0 != SPI_SETDESKWALLPAPER.0 as usize => {}
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_APP + 1,
                    WPARAM(message as usize),
                    LPARAM(w.0 as isize),
                );
            }
            _ => return DefWindowProcW(hwnd, message, w, l),
        }
    }
    LRESULT(0)
}

fn fullscreen() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        let mut r = RECT::default();
        if fg.is_invalid()
            || fg == GetShellWindow()
            || GetWindowRect(fg, &mut r).is_err()
            || r.left > 0
            || r.top > 0
            || r.right < GetSystemMetrics(SM_CXSCREEN)
            || r.bottom < GetSystemMetrics(SM_CYSCREEN)
            || (IsZoomed(fg).as_bool() && GetWindowLongW(fg, GWL_STYLE) as u32 & WS_CAPTION.0 != 0)
        {
            return false;
        }
        let mut name = [0; 128];
        let len = GetClassNameW(fg, &mut name) as usize;
        !matches!(
            String::from_utf16_lossy(&name[..len]).as_str(),
            "WorkerW" | "Progman"
        )
    }
}

fn session(
    hwnd: HWND,
    live: &mut bool,
    mode: &str,
    watch: &mut Option<std::process::Child>,
    bar: &mut Option<menubar::AppBar>,
    popup: HWND,
    settings: &mut settings::Settings,
) -> Result<bool> {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);
        let dock = if mode.starts_with("--dock") {
            Some(dock::Dock::new(width, height)?)
        } else {
            None
        };
        let area = dock
            .as_ref()
            .map_or_else(|| Area::capsule(width, dpi), |d| d.area);
        if area.x < 0 || area.y + area.h > GetSystemMetrics(SM_CYSCREEN) {
            return Err(Error::new(E_FAIL, "Display too small"));
        }
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            area.x,
            area.y,
            area.w,
            area.h,
            SWP_NOACTIVATE,
        )?;
        let mut renderer = Renderer::new(hwnd, area, dpi, dock)?;
        if mode == "--baseline" {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            println!("Baseline");
        }
        if let Some(d) = &mut renderer.dock {
            d.clip(hwnd);
            if watch.is_none() {
                *watch = Some(taskbar::spawn()?);
            }
        }
        let mut menu = if let Some(bar) = bar {
            bar.position()?;
            Some(menubar::MenuBar::new(bar, &renderer, settings.hwnd)?)
        } else {
            None
        };
        if let Some(m) = &mut menu {
            m.preferences(settings.p.collapsed, settings.p.volume)?;
        }
        let mut sheet = None;
        if settings.open {
            sheet = Some(settings.show(&renderer, *live)?);
        }
        let shell_message = RegisterWindowMessageW(w!("SHELLHOOK"));
        let mut panel: Option<Renderer> = None;
        let mut rescan = false;
        let mut ticks = 0u32;
        let mut tucked = false;
        let mut capture = None;
        let mut hidden = false;
        let mut full = false;
        let mut refresh = true;
        let mut msg = MSG::default();
        loop {
            if refresh {
                drop(capture.take());
                if let Some(d) = &mut renderer.dock {
                    d.preview(false, *live);
                }
                full = fullscreen();
                if full {
                    panel = None;
                }
                if sheet.is_some() {
                    settings.visibility(!full);
                }
                hidden = full || tucked;
                if panel.is_some()
                    && *live
                    && SetWindowDisplayAffinity(popup, WDA_EXCLUDEFROMCAPTURE).is_err()
                {
                    *live = false;
                }
                if let Some(menu) = &mut menu {
                    if *live && menu.affinity(true).is_err() {
                        *live = false;
                    }
                    menu.visible(!full)?;
                }
                if hidden {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    println!("Paused");
                }
                if (!hidden || panel.is_some()) && mode != "--baseline" {
                    if *live {
                        match Capture::start(hwnd, &renderer, panel.as_ref()) {
                            Ok(source) => {
                                capture = Some(source);
                                println!("Capture");
                            }
                            Err(e) => {
                                eprintln!("Capture unavailable: {e}");
                                *live = false;
                            }
                        }
                    }
                    if capture.is_none() {
                        if !hidden {
                            renderer.wallpaper()?;
                        }
                        if let Some(p) = &panel {
                            p.wallpaper()?;
                            SetWindowDisplayAffinity(popup, WDA_NONE)?;
                        }
                        SetWindowDisplayAffinity(hwnd, WDA_NONE)?;
                        println!("Eco");
                    }
                    if !hidden {
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                    if panel.is_some() && !IsWindowVisible(popup).as_bool() {
                        let _ = ShowWindow(popup, SW_SHOWNOACTIVATE);
                        let _ = SetForegroundWindow(popup);
                    }
                }
                if !*live && let Some(menu) = &menu {
                    menu.affinity(false)?;
                }
                if let Some(s) = &sheet {
                    settings.paint(s, &renderer, *live, false)?;
                }
                refresh = false;
            }
            if let Some(source) = &mut capture {
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if let Err(e) = source.next(&mut renderer, hidden, panel.as_mut()) {
                        eprintln!("Capture interrupted: {e}");
                        *live = false;
                        refresh = true;
                    }
                    continue;
                }
            } else if GetMessageW(&mut msg, None, 0, 0).0 == -1 {
                return Err(Error::from_thread());
            }
            let mut dock_dirty = false;
            match msg.message {
                WM_QUIT => break,
                settings::OPEN if !full && menu.is_some() => {
                    refresh = panel.take().is_some();
                    if msg.wParam.0 == 1 {
                        settings.about();
                    }
                    if let Some(s) = &sheet {
                        settings.paint(s, &renderer, *live, false)?;
                        settings.raise();
                    } else {
                        sheet = Some(settings.show(&renderer, *live)?);
                    }
                }
                _ if msg.hwnd == settings.hwnd && !msg.hwnd.is_invalid() => {
                    if let Some(surface) = &sheet {
                        let before = *live;
                        if settings.message(&msg, surface, &mut renderer, live, hwnd)? {
                            sheet = None;
                        }
                        refresh |= before != *live;
                        if settings.changed {
                            settings.changed = false;
                            if let Some(m) = &mut menu {
                                m.preferences(settings.p.collapsed, settings.p.volume)?;
                            }
                        }
                    } else {
                        DispatchMessageW(&msg);
                    }
                }
                WM_APP => {
                    *live = !*live;
                    refresh = true;
                }
                settings::RESIZE if sheet.is_some() && !full => {
                    drop(sheet.take());
                    sheet = Some(settings.show(&renderer, *live)?);
                }
                m if m == WM_APP + 1 && msg.wParam.0 == WM_SETTINGCHANGE as usize => {
                    if !*live && mode != "--baseline" {
                        renderer.wallpaper()?;
                        if let Some(p) = &panel {
                            p.wallpaper()?;
                        }
                    }
                }
                m if m == WM_APP + 1 => {
                    if width == GetSystemMetrics(SM_CXSCREEN)
                        && height == GetSystemMetrics(SM_CYSCREEN)
                        && dpi == GetDpiForWindow(hwnd)
                    {
                        continue;
                    }
                    println!(
                        "Display refresh: message {} parameter {}",
                        msg.wParam.0, msg.lParam.0
                    );
                    return Ok(true);
                }
                m if m == shell_message
                    && matches!(
                        msg.wParam.0 as u32,
                        HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED
                    ) =>
                {
                    rescan = true
                }
                controls::TOGGLE | search::TOGGLE | WM_HOTKEY
                    if !full && let Some(menu) = &menu =>
                {
                    if msg.message == WM_HOTKEY
                        && (!settings.hotkey
                            || msg.wParam.0 != search::HOTKEY as usize
                            || msg.hwnd != hwnd)
                    {
                        continue;
                    }
                    let search = msg.message != controls::TOGGLE;
                    let same = panel
                        .as_ref()
                        .is_some_and(|p| matches!(p.popup, Some(Panel::Search(_))) == search);
                    drop(panel.take());
                    if !same {
                        // Hiding the previous popup can enqueue a focus-loss close for this shared HWND.
                        let _ = PeekMessageW(
                            &mut msg,
                            Some(popup),
                            controls::CLOSE,
                            controls::CLOSE,
                            PM_REMOVE,
                        );
                        let opened = if search {
                            search::Search::open(popup, &renderer, settings.hotkey)
                        } else {
                            controls::Controls::open(popup, menu.hwnd, &renderer)
                        };
                        match opened {
                            Ok(p) => panel = Some(p),
                            Err(e) => eprintln!("Cannot open panel: {e}"),
                        }
                    }
                    refresh = true;
                }
                controls::CLOSE if msg.hwnd == popup => {
                    if panel.take().is_some() {
                        refresh = true;
                    }
                }
                _ if msg.hwnd == popup && !popup.is_invalid() => {
                    if let Some(p) = &mut panel
                        && let Some(c) = &mut p.popup
                    {
                        let update = match c {
                            Panel::Controls(c) => c.message(&msg),
                            Panel::Search(s) => s.message(&msg),
                        };
                        match update {
                            Ok(true) if !*live || p.frames > 0 => p.draw(*live)?,
                            Err(e) => eprintln!("Control: {e}"),
                            _ => {}
                        }
                    } else {
                        DispatchMessageW(&msg);
                    }
                }
                menubar::REPOSITION => {
                    if let Some(bar) = bar
                        && bar.position()?
                    {
                        println!("AppBar moved");
                        return Ok(true);
                    }
                }
                menubar::REREGISTER => {
                    if let Some(bar) = bar {
                        bar.register()?;
                        println!("Taskbar recreated");
                        return Ok(true);
                    }
                }
                WM_TIMER if msg.wParam.0 == dock::BOUNCE => {
                    if let Some(d) = &mut renderer.dock {
                        d.tick(hwnd);
                        if !hidden {
                            renderer.draw(*live)?;
                        }
                    }
                }
                WM_TIMER => {
                    if let Some(s) = &sheet
                        && settings.poll_battery()
                    {
                        settings.paint(s, &renderer, *live, true)?;
                    }
                    if let Some(child) = watch
                        && let Some(status) = child.try_wait()?
                    {
                        if !status.success() {
                            taskbar::recover_if_alone()?;
                        }
                        break;
                    }
                    if let Some(d) = &mut renderer.dock {
                        ticks = ticks.wrapping_add(1);
                        rescan |= ticks.is_multiple_of(40);
                        if panel.is_none() && !d.busy() && std::mem::take(&mut rescan) {
                            dock_dirty = d.sync()?;
                        }
                        if !dock_dirty && let Ok((x, y)) = d.cursor() {
                            tucked = d.auto_hide
                                && if tucked {
                                    y < 120. || !d.inside(x, y)
                                } else {
                                    !d.inside(x, y)
                                };
                            if !hidden && d.hover(hwnd, x, y) {
                                renderer.draw(*live)?;
                            }
                        }
                    }
                    let now = fullscreen();
                    refresh = now != full || (now || tucked) != hidden;
                    if !now && let Some(menu) = &mut menu {
                        menu.update()?;
                    }
                }
                _ if menu.as_ref().is_some_and(|m| m.hwnd == msg.hwnd) => {
                    let m = menu.as_mut().unwrap();
                    m.message(&msg, &renderer.gpu)?;
                    if settings.p.collapsed != m.collapsed {
                        settings.p.collapsed = m.collapsed;
                        settings.save();
                        if let Some(s) = &sheet {
                            settings.paint(s, &renderer, *live, false)?;
                        }
                    }
                }
                WM_MOUSEMOVE | WM_MOUSEHOVER | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP
                | WM_RBUTTONUP
                    if msg.hwnd == hwnd && renderer.dock.is_some() =>
                {
                    let d = renderer.dock.as_mut().unwrap();
                    let x = (msg.lParam.0 as i16) as f32 / d.scale;
                    let y = ((msg.lParam.0 >> 16) as i16) as f32 / d.scale;
                    match msg.message {
                        WM_MOUSEMOVE => {
                            if settings.p.previews && !hidden && panel.is_none() {
                                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                    dwFlags: TME_HOVER | TME_LEAVE,
                                    hwndTrack: hwnd,
                                    dwHoverTime: 400,
                                });
                            }
                            if d.hover(hwnd, x, y) {
                                renderer.draw(*live)?;
                            }
                        }
                        WM_MOUSEHOVER => {
                            d.preview(settings.p.previews && !hidden && panel.is_none(), *live)
                        }
                        WM_MOUSELEAVE => d.preview(false, *live),
                        WM_LBUTTONDOWN => d.press(hwnd, x),
                        _ => {
                            let before = *live;
                            let result = if msg.message == WM_LBUTTONUP {
                                d.release(hwnd, x, y)
                            } else {
                                d.menu(hwnd, x, live, &renderer.gpu)
                            };
                            match result {
                                Ok(true) => dock_dirty = true,
                                Ok(false) => {
                                    refresh = before != *live;
                                    if msg.message == WM_LBUTTONUP {
                                        renderer.draw(*live)?;
                                    }
                                }
                                Err(e) => eprintln!("{e}"),
                            }
                        }
                    }
                }
                _ => {
                    DispatchMessageW(&msg);
                }
            }
            if dock_dirty {
                let resized = renderer.layout_dock(hwnd, width, height)?;
                if resized
                    && let Some(source) = &mut capture
                    && let Err(e) = source.resize(&renderer)
                {
                    eprintln!("Capture interrupted: {e}");
                    *live = false;
                    refresh = true;
                    continue;
                }
                if !hidden {
                    if resized && !*live {
                        renderer.wallpaper()?;
                    } else {
                        renderer.draw(*live)?;
                    }
                }
            }
        }
        if let Some(p) = &panel {
            let name = if matches!(p.popup, Some(Panel::Search(_))) {
                "Search"
            } else {
                "Controls"
            };
            println!("{name} live frames: {}", p.frames);
        }
        println!("Live frames: {}", renderer.frames);
        Ok(false)
    }
}

fn overlay(
    instance: HINSTANCE,
    class: windows::core::PCWSTR,
    proc: WNDPROC,
    cursor: windows::core::PCWSTR,
) -> Result<HWND> {
    unsafe {
        if RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: class,
            lpfnWndProc: proc,
            hCursor: LoadCursorW(None, cursor)?,
            ..Default::default()
        }) == 0
        {
            return Err(Error::from_thread());
        }
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            class,
            class,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

fn check_notifications() -> Result<()> {
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus as Access,
    };
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;

    let mut len = 0;
    match unsafe { GetCurrentPackageFullName(&mut len, None) } {
        APPMODEL_ERROR_NO_PACKAGE => {
            println!("Notifications unavailable: APPMODEL_ERROR_NO_PACKAGE (15700)");
            return Ok(());
        }
        ERROR_INSUFFICIENT_BUFFER => {}
        status => return status.ok(),
    }
    let mut name = vec![0; len as usize];
    unsafe { GetCurrentPackageFullName(&mut len, Some(PWSTR(name.as_mut_ptr()))).ok()? };
    println!(
        "Package: {}",
        String::from_utf16_lossy(&name[..len as usize - 1])
    );
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result =
        UserNotificationListener::Current().and_then(|listener| listener.GetAccessStatus());
    unsafe { CoUninitialize() };
    let status = match result? {
        Access::Allowed => "allowed",
        Access::Denied => "denied",
        Access::Unspecified => "unspecified",
        _ => "unknown",
    };
    println!("Notification access: {status}");
    Ok(())
}

fn run() -> Result<()> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "--dock".into());
    if mode == "--check-notifications" {
        return check_notifications();
    }
    if mode == "--restore" {
        return taskbar::restore();
    }
    if mode == "--watch" {
        return taskbar::watch(
            std::env::args()
                .nth(2)
                .and_then(|p| p.parse().ok())
                .ok_or_else(|| Error::new(E_INVALIDARG, "Missing PID"))?,
        );
    }
    if !matches!(
        mode.as_str(),
        "--eco" | "--capture" | "--baseline" | "--dock" | "--dock-eco"
    ) {
        return Err(Error::new(
            E_INVALIDARG,
            "Use --dock, --dock-eco, --restore, --check-notifications, --capture, --eco or --baseline",
        ));
    }
    let mut live = matches!(mode.as_str(), "--capture" | "--dock");
    let mut watch = None;
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let hwnd = overlay(instance, w!("glasshell"), Some(window), IDC_HAND)?;
        let mut bar = mode
            .starts_with("--dock")
            .then(|| menubar::AppBar::new(instance))
            .transpose()?;
        if SetTimer(Some(hwnd), 1, 500, None) == 0 {
            return Err(Error::from_thread());
        }
        let subscribed = mode.starts_with("--dock") && RegisterShellHookWindow(hwnd).as_bool();
        let popup = if bar.is_some() {
            controls::create(instance)?
        } else {
            HWND::default()
        };
        let mut settings = settings::Settings::new(instance, hwnd, bar.is_some())?;
        if mode == "--dock" && settings.p.eco {
            live = false;
        }
        if bar.is_some() {
            println!(
                "Alt+Space: {}",
                if settings.hotkey {
                    "registered"
                } else {
                    "unavailable"
                }
            );
            if std::env::args().any(|s| s == "--search") {
                PostMessageW(Some(hwnd), search::TOGGLE, WPARAM(0), LPARAM(0))?;
            } else if std::env::args().any(|s| s == "--controls") {
                PostMessageW(Some(hwnd), controls::TOGGLE, WPARAM(0), LPARAM(0))?;
            }
        }
        while session(
            hwnd,
            &mut live,
            &mode,
            &mut watch,
            &mut bar,
            popup,
            &mut settings,
        )? {}
        if settings.hotkey {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(
                Some(hwnd),
                search::HOTKEY,
            );
        }
        if !popup.is_invalid() {
            DestroyWindow(popup)?;
        }
        drop(settings);
        drop(bar);
        if subscribed {
            let _ = DeregisterShellHookWindow(hwnd);
        }
        DestroyWindow(hwnd)?;
        CoUninitialize();
    }
    Ok(())
}

fn main() -> Result<()> {
    run()
}
