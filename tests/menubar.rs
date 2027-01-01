use std::{process::Command, thread::sleep, time::Duration};
use windows::{
    Win32::{
        Foundation::*,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Result, w},
};

fn work_area() -> Result<RECT> {
    let mut rc = RECT::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut rc as *mut RECT).cast()),
            Default::default(),
        )?;
    }
    Ok(rc)
}

struct Shell(std::process::Child);

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "requires an idle Windows desktop, temporarily hides the taskbar"]
fn restore_releases_the_work_area_with_a_popup_open() -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        assert!(
            FindWindowW(w!("glasshell"), None).is_err(),
            "Close glasshell first"
        );
        let claim = || RegisterHotKey(None, 77, MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32);
        if claim().is_ok() {
            UnregisterHotKey(None, 77)?;
            check_shell(false)?;
            claim()?;
            let result = check_shell(true);
            UnregisterHotKey(None, 77)?;
            result
        } else {
            check_shell(true)
        }
    }
}

fn check_shell(conflict: bool) -> Result<()> {
    let exe = env!("CARGO_BIN_EXE_glasshell");
    unsafe {
        let before = work_area()?;
        let tray = FindWindowW(w!("Shell_TrayWnd"), None)?;
        let was_visible = IsWindowVisible(tray);
        let profile = std::env::temp_dir().join(format!("glasshell-test-{}", std::process::id()));
        std::fs::create_dir_all(&profile)?;
        let log = profile.join("session.log");
        let mut shell = Shell(
            Command::new(exe)
                .arg("--dock-eco")
                .env("LOCALAPPDATA", profile)
                .stdout(std::fs::File::create(&log)?)
                .spawn()?,
        );
        let child = &mut shell.0;
        let owned = |hwnd: HWND| {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            pid == child.id() && IsWindowVisible(hwnd).as_bool()
        };

        let wait_for = |class: windows::core::PCWSTR| {
            for _ in 0..100 {
                if let Ok(hwnd) = FindWindowW(class, None)
                    && owned(hwnd)
                {
                    return hwnd;
                }
                sleep(Duration::from_millis(50));
            }
            panic!(
                "Timed out waiting for {}",
                class.to_string().unwrap_or_default()
            )
        };
        let bar = wait_for(w!("glasshell.MenuBar"));
        let mut rect = RECT::default();
        GetWindowRect(bar, &mut rect)?;
        assert!(rect.bottom > before.top);
        assert_eq!(work_area()?.top, rect.bottom);
        let main = wait_for(w!("glasshell"));
        if !conflict {
            let width = || -> Result<i32> {
                let mut r = RECT::default();
                GetWindowRect(main, &mut r)?;
                Ok(r.right - r.left)
            };
            let initial = width()?;
            let probe = CreateWindowExW(
                WS_EX_APPWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Dock probe"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                50,
                50,
                180,
                90,
                None,
                None,
                None,
                None,
            )?;
            for opened in [true, false] {
                if !opened {
                    DestroyWindow(probe)?;
                }
                let event = if opened {
                    HSHELL_WINDOWCREATED
                } else {
                    HSHELL_WINDOWDESTROYED
                };
                PostMessageW(
                    Some(main),
                    RegisterWindowMessageW(w!("SHELLHOOK")),
                    WPARAM(event as usize),
                    LPARAM(0),
                )?;
                for _ in 0..100 {
                    if (width()? > initial) == opened {
                        break;
                    }
                    sleep(Duration::from_millis(50));
                }
                assert_eq!((width()? - initial).signum(), i32::from(opened));
            }
        }
        for (message, param) in [
            (WM_SETTINGCHANGE, 0),
            (WM_SETTINGCHANGE, SPI_SETDESKWALLPAPER.0),
            (WM_DISPLAYCHANGE, 32),
        ] {
            SendMessageW(main, message, Some(WPARAM(param as usize)), Some(LPARAM(0)));
        }
        if !conflict {
            for i in 0..12 {
                PostMessageW(Some(bar), WM_APP + 12, WPARAM(0), LPARAM(0))?;
                let settings = wait_for(w!("glasshell.settings"));
                if i == 0 {
                    let mut r = RECT::default();
                    GetWindowRect(settings, &mut r)?;
                    let scale = |n| n * (r.right - r.left) / 740;
                    PostMessageW(
                        Some(settings),
                        WM_LBUTTONUP,
                        WPARAM(0),
                        LPARAM(((scale(25) << 16) | scale(70)) as isize),
                    )?;
                    sleep(Duration::from_millis(400));
                }
                PostMessageW(Some(settings), WM_CLOSE, WPARAM(0), LPARAM(0))?;
                for _ in 0..100 {
                    if !owned(settings) {
                        break;
                    }
                    sleep(Duration::from_millis(50));
                }
                assert!(!owned(settings));
            }
        }
        let height = rect.bottom - rect.top;
        let center = height / 2;
        let x = rect.right - rect.left - 161 * height / 32;
        let toggle = || {
            PostMessageW(
                Some(bar),
                WM_LBUTTONUP,
                WPARAM(0),
                LPARAM(((center << 16) | x) as isize),
            )
        };
        for i in 0..if conflict { 0 } else { 12 } {
            toggle()?;
            let panel = wait_for(w!("glasshell.Controls"));
            let mut bounds = RECT::default();
            GetWindowRect(panel, &mut bounds)?;
            assert_eq!(bounds.right - bounds.left, (316 * height + 16) / 32);
            assert_eq!(bounds.bottom - bounds.top, (508 * height + 16) / 32);
            sleep(Duration::from_millis(300));
            assert!(owned(panel));
            if i % 2 == 0 {
                PostMessageW(Some(panel), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0))?;
            } else {
                toggle()?;
            }
            for _ in 0..100 {
                if !owned(panel) {
                    break;
                }
                sleep(Duration::from_millis(50));
            }
            assert!(!owned(panel), "Controls still visible after cycle {i}");
        }
        let magnifier = rect.right - rect.left - 203 * height / 32;
        let click = || {
            PostMessageW(
                Some(bar),
                WM_LBUTTONUP,
                WPARAM(0),
                LPARAM(((center << 16) | magnifier) as isize),
            )
        };
        let hotkey = || PostMessageW(Some(main), WM_HOTKEY, WPARAM(4), LPARAM((32 << 16) | 1));
        if conflict {
            hotkey()?;
            sleep(Duration::from_millis(350));
            assert!(!owned(FindWindowW(w!("glasshell.Controls"), None)?));
        }
        for i in 0..if conflict { 1 } else { 12 } {
            if i % 2 == 0 {
                click()?;
            } else {
                hotkey()?;
            }
            let panel = wait_for(w!("glasshell.Controls"));
            let mut bounds = RECT::default();
            GetWindowRect(panel, &mut bounds)?;
            assert!(bounds.right - bounds.left > bounds.bottom - bounds.top);
            let coord = |n: i32| n * (bounds.right - bounds.left) / 668;
            PostMessageW(
                Some(panel),
                WM_LBUTTONUP,
                WPARAM(0),
                LPARAM(((coord(100) << 16) | coord(414)) as isize),
            )?;
            for code in "звук".encode_utf16() {
                PostMessageW(Some(panel), WM_CHAR, WPARAM(code as usize), LPARAM(0))?;
            }
            sleep(Duration::from_millis(320));
            assert!(owned(panel));
            if i % 2 == 0 {
                PostMessageW(
                    Some(panel),
                    WM_KEYDOWN,
                    WPARAM(VK_ESCAPE.0 as usize),
                    LPARAM(0),
                )?;
            } else {
                hotkey()?;
            }
            for _ in 0..100 {
                if !owned(panel) {
                    break;
                }
                sleep(Duration::from_millis(50));
            }
            assert!(!owned(panel), "Search still visible after cycle {i}");
        }
        PostMessageW(
            Some(bar),
            WM_LBUTTONUP,
            WPARAM(0),
            LPARAM(((center << 16) | center) as isize),
        )?;
        let flyout = wait_for(w!("glasshell.Flyout"));
        // First command opens About. Arrow navigation must skip separators.
        for key in [VK_DOWN, VK_DOWN, VK_UP, VK_RETURN] {
            PostMessageW(Some(flyout), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0))?;
        }
        let settings = wait_for(w!("glasshell.settings"));
        assert!(!owned(flyout));
        PostMessageW(Some(settings), WM_CLOSE, WPARAM(0), LPARAM(0))?;
        for _ in 0..100 {
            if !owned(settings) {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        assert!(!owned(settings));
        PostMessageW(
            Some(bar),
            WM_LBUTTONUP,
            WPARAM(0),
            LPARAM(((center << 16) | center) as isize),
        )?;
        wait_for(w!("glasshell.Flyout"));
        assert!(Command::new(exe).arg("--restore").status()?.success());
        for _ in 0..60 {
            if child.try_wait()?.is_some() {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        assert!(
            child.try_wait()?.is_some_and(|status| status.success()),
            "glasshell did not exit normally"
        );
        assert_eq!(work_area()?, before);
        assert_eq!(IsWindowVisible(tray), was_visible);
        let trace = std::fs::read_to_string(log)?;
        assert_eq!(trace.matches("glasshell | ").count(), 1, "{trace}");
        if !conflict {
            // Twelve opens, one zoom, then About from the menu.
            assert_eq!(trace.matches("Settings ready:").count(), 14, "{trace}");
        }
    }
    Ok(())
}
