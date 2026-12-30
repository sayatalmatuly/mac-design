use std::{process::Command, thread::sleep, time::Duration};
use windows::{
    Win32::{
        Foundation::*,
        UI::{HiDpi::*, WindowsAndMessaging::*},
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
    let exe = env!("CARGO_BIN_EXE_glasshell");
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        assert!(
            FindWindowW(w!("glasshell"), None).is_err(),
            "Close glasshell first"
        );
        let before = work_area()?;
        let tray = FindWindowW(w!("Shell_TrayWnd"), None)?;
        let was_visible = IsWindowVisible(tray);
        let mut shell = Shell(Command::new(exe).arg("--dock-eco").spawn()?);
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
            panic!("Timed out waiting for a glasshell window")
        };
        let bar = wait_for(w!("glasshell.MenuBar"));
        let mut rect = RECT::default();
        GetWindowRect(bar, &mut rect)?;
        assert!(rect.bottom > before.top);
        assert_eq!(work_area()?.top, rect.bottom);
        let center = (rect.bottom - rect.top) / 2;
        PostMessageW(
            Some(bar),
            WM_LBUTTONUP,
            WPARAM(0),
            LPARAM(((center << 16) | center) as isize),
        )?;
        wait_for(w!("#32768"));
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
    }
    Ok(())
}
