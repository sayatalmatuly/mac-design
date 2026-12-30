#![windows_subsystem = "windows"]

mod capture;
mod geometry;
mod render;

use capture::Capture;
use geometry::Area;
use render::Renderer;
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, LibraryLoader::*},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{Error, Result, w},
};

unsafe extern "system" fn window(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_CLOSE | WM_RBUTTONUP => PostQuitMessage(0),
            WM_LBUTTONUP => {
                let _ = PostMessageW(Some(hwnd), WM_APP, w, l);
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                let _ = PostMessageW(Some(hwnd), WM_APP + 1, w, l);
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
            || IsZoomed(fg).as_bool()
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

fn session(hwnd: HWND, live: &mut bool, baseline: bool) -> Result<bool> {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        let area = Area::capsule(GetSystemMetrics(SM_CXSCREEN), dpi);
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
        let mut renderer = Renderer::new(hwnd, area, dpi)?;
        let mut capture = None;
        let mut hidden = false;
        let mut refresh = true;
        let mut msg = MSG::default();
        loop {
            if refresh {
                drop(capture.take());
                hidden = fullscreen();
                if hidden {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    println!("Paused");
                } else if !baseline {
                    if *live {
                        match Capture::start(hwnd, &renderer) {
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
                        renderer.wallpaper()?;
                        SetWindowDisplayAffinity(hwnd, WDA_NONE)?;
                        println!("Eco");
                    }
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                refresh = false;
            }
            if let Some(source) = &mut capture {
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if let Err(e) = source.next(&mut renderer) {
                        eprintln!("Capture interrupted: {e}");
                        *live = false;
                        refresh = true;
                    }
                    continue;
                }
            } else if GetMessageW(&mut msg, None, 0, 0).0 == -1 {
                return Err(Error::from_thread());
            }
            match msg.message {
                WM_QUIT => {
                    println!("Live frames: {}", renderer.frames);
                    return Ok(false);
                }
                WM_APP => {
                    *live = !*live;
                    refresh = true;
                }
                m if m == WM_APP + 1 => return Ok(true),
                WM_TIMER => refresh = fullscreen() != hidden,
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

fn run() -> Result<()> {
    let mode = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "--capture".into());
    if !matches!(mode.as_str(), "--eco" | "--capture" | "--baseline") {
        return Err(Error::new(
            E_INVALIDARG,
            "Use --capture, --eco or --baseline",
        ));
    }
    let mut live = mode == "--capture";
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("glasshell");
        if RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: class,
            lpfnWndProc: Some(window),
            hCursor: LoadCursorW(None, IDC_HAND)?,
            ..Default::default()
        }) == 0
        {
            return Err(Error::from_thread());
        }
        let hwnd = CreateWindowExW(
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
        )?;
        if SetTimer(Some(hwnd), 1, 500, None) == 0 {
            return Err(Error::from_thread());
        }
        while session(hwnd, &mut live, mode == "--baseline")? {}
        DestroyWindow(hwnd)?;
        CoUninitialize();
    }
    Ok(())
}

fn main() -> Result<()> {
    run()
}
