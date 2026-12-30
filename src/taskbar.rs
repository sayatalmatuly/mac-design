use std::{
    process::{Child, Command},
    time::Duration,
};
use windows::{
    Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*},
    core::{Error, PCWSTR, Result, w},
};

const STOP: PCWSTR = w!("Local\\glasshell.restore");
const MARK: PCWSTR = w!("glasshell.wasVisible");

fn bar() -> Result<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }
}

// The marker belongs to this Explorer window. A replacement window starts with its own state.
fn show_original() -> Result<()> {
    unsafe {
        if let Ok(hwnd) = bar()
            && !GetPropW(hwnd, MARK).is_invalid()
        {
            ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE).ok()?;
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(20));
                if IsWindowVisible(hwnd).as_bool() {
                    RemovePropW(hwnd, MARK)?;
                    return Ok(());
                }
            }
            return Err(Error::new(E_FAIL, "Explorer did not restore the taskbar"));
        }
        Ok(())
    }
}

pub fn restore() -> Result<()> {
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, STOP) {
            SetEvent(event)?;
            CloseHandle(event)?;
            return Ok(());
        }
    }
    show_original()
}

pub fn watching() -> Result<bool> {
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, STOP) {
            CloseHandle(event)?;
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn recover_if_alone() -> Result<()> {
    if watching()? { Ok(()) } else { show_original() }
}

pub fn spawn() -> Result<Child> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--watch")
        .arg(std::process::id().to_string())
        .spawn()?;
    // Do not sample the taskbar behind the dock on the first frame.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(20));
        if child.try_wait()?.is_some() {
            recover_if_alone()?;
            return Err(Error::new(E_FAIL, "Cannot start another watchdog"));
        }
        if bar().is_ok_and(|hwnd| unsafe { !IsWindowVisible(hwnd).as_bool() }) {
            return Ok(child);
        }
    }
    Err(Error::new(E_FAIL, "Explorer did not hide the taskbar"))
}

// Only this process hides the taskbar, after acquiring both handles. It owns them until exit.
pub fn watch(pid: u32) -> Result<()> {
    unsafe {
        let parent = OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )?;
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        QueryFullProcessImageNameW(
            parent,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(path.as_mut_ptr()),
            &mut len,
        )?;
        if std::env::current_exe()?
            != std::path::Path::new(&String::from_utf16_lossy(&path[..len as usize]))
        {
            return Err(Error::new(E_ACCESSDENIED, "Invalid parent"));
        }
        SetLastError(WIN32_ERROR(0));
        let stop = CreateEventW(None, true, false, STOP)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Err(Error::new(E_FAIL, "Dock already running"));
        }
        let result = (|| -> Result<()> {
            loop {
                if let Ok(hwnd) = bar()
                    && IsWindowVisible(hwnd).as_bool()
                {
                    SetPropW(hwnd, MARK, Some(HANDLE(std::ptr::dangling_mut())))?;
                    ShowWindowAsync(hwnd, SW_HIDE).ok()?;
                }
                match WaitForMultipleObjects(&[parent, stop], false, 500) {
                    WAIT_TIMEOUT => continue,
                    WAIT_FAILED => return Err(Error::from_thread()),
                    _ => return Ok(()),
                }
            }
        })();
        show_original()?;
        result
    }
}
