use std::{
    fs,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Dwm::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        Storage::Packaging::Appx::GetApplicationUserModelId,
        System::{Com::*, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{BOOL, Error, HSTRING, Interface, PWSTR, Result},
};

pub const TRASH: &str = "shell:RecycleBinFolder";
pub struct App {
    pub path: String,
    pub launch: String,
    pub windows: Vec<HWND>,
    pub pinned: bool,
    pub bitmap: Option<ID2D1Bitmap>,
}

impl App {
    pub fn new(path: String, launch: String, pinned: bool) -> Self {
        Self {
            path,
            launch,
            windows: vec![],
            pinned,
            bitmap: None,
        }
    }

    pub fn name(&self) -> &str {
        Path::new(&self.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&self.path)
    }

    pub fn activate(&self) -> Result<()> {
        unsafe {
            if let Some(&hwnd) = self.windows.first()
                && IsWindow(Some(hwnd)).as_bool()
            {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
                return Ok(());
            }
        }
        open(&self.launch)
    }
}

pub fn open(target: &str) -> Result<()> {
    unsafe {
        if ShellExecuteW(
            None,
            None,
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        )
        .0 as usize
            <= 32
        {
            return Err(Error::new(E_FAIL, format!("Не удалось открыть {target}")));
        }
    }
    Ok(())
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if IsWindowVisible(hwnd).as_bool()
            && GetWindowTextLengthW(hwnd) > 0
            && (style & WS_EX_APPWINDOW.0 != 0
                || (style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 == 0
                    && GetWindow(hwnd, GW_OWNER).is_err()))
        {
            let mut cloaked = 0u32;
            let _ =
                DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            if cloaked == 0 {
                (*(data.0 as *mut Vec<HWND>)).push(hwnd);
            }
        }
    }
    BOOL(1)
}

pub fn from_window(hwnd: HWND) -> Result<Option<App>> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return Ok(None);
        }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Ok(None);
        };
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let mut id = [0u16; 256];
        let mut n = id.len() as u32;
        let packaged = GetApplicationUserModelId(handle, &mut n, Some(PWSTR(id.as_mut_ptr())))
            == ERROR_SUCCESS
            && n > 1;
        CloseHandle(handle)?;
        if result.is_err() {
            return Ok(None);
        }
        let path = String::from_utf16_lossy(&path[..len as usize]);
        let launch = if packaged {
            format!(
                "shell:AppsFolder\\{}",
                String::from_utf16_lossy(&id[..n as usize - 1])
            )
        } else {
            path.clone()
        };
        let mut app = App::new(path, launch, false);
        app.windows.push(hwnd);
        Ok(Some(app))
    }
}

pub fn running() -> Result<Vec<App>> {
    let mut handles = Vec::<HWND>::new();
    let mut apps = Vec::<App>::new();
    unsafe {
        EnumWindows(
            Some(collect),
            LPARAM((&mut handles as *mut Vec<HWND>) as isize),
        )?;
        for hwnd in handles {
            let Some(app) = from_window(hwnd)? else {
                continue;
            };
            if let Some(entry) = apps
                .iter_mut()
                .find(|a| a.launch.eq_ignore_ascii_case(&app.launch))
            {
                entry.windows.push(hwnd);
            } else {
                apps.push(app);
            }
        }
    }
    Ok(apps)
}

fn links(relative: &str) -> Vec<PathBuf> {
    let Some(root) = std::env::var_os("APPDATA") else {
        return vec![];
    };
    let mut files: Vec<_> = fs::read_dir(PathBuf::from(root).join(relative))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("lnk")))
        .collect();
    files
        .sort_by_cached_key(|p| std::cmp::Reverse(fs::metadata(p).and_then(|m| m.modified()).ok()));
    files
}

fn resolve(link: &Path) -> Result<String> {
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell
            .cast::<IPersistFile>()?
            .Load(&HSTRING::from(link.as_os_str()), STGM_READ)?;
        let mut path = [0u16; 1024];
        shell.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        Ok(String::from_utf16_lossy(
            &path[..path.iter().position(|&c| c == 0).unwrap_or(path.len())],
        ))
    }
}

pub fn initial_pins() -> Vec<App> {
    let mut pins = Vec::new();
    let explorer =
        PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("explorer.exe");
    for path in std::iter::once(explorer.to_string_lossy().to_string()).chain(
        links(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")
            .iter()
            .filter_map(|p| resolve(p).ok()),
    ) {
        if path.to_ascii_lowercase().ends_with(".exe")
            && Path::new(&path).is_file()
            && !pins
                .iter()
                .any(|a: &App| a.path.eq_ignore_ascii_case(&path))
        {
            pins.push(App::new(path.clone(), path, true));
        }
    }
    pins
}

pub fn recent(app: &App) -> Vec<String> {
    let mut result = Vec::new();
    for link in links(r"Microsoft\Windows\Recent").into_iter().take(48) {
        let Ok(path) = resolve(&link) else { continue };
        let file = Path::new(&path);
        if !file.is_absolute() || path.starts_with(r"\\") {
            continue;
        }
        let Some(ext) = file.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if matches!(
            ext.to_ascii_lowercase().as_str(),
            "exe" | "lnk" | "cmd" | "bat" | "ps1" | "com" | "msi" | "url"
        ) {
            continue;
        }
        let mut exe = [0u16; 1024];
        let mut n = exe.len() as u32;
        unsafe {
            if AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_EXECUTABLE,
                &HSTRING::from(format!(".{ext}")),
                None,
                Some(PWSTR(exe.as_mut_ptr())),
                &mut n,
            ) != S_OK
                || n < 2
            {
                continue;
            }
        }
        if String::from_utf16_lossy(&exe[..n as usize - 1]).eq_ignore_ascii_case(&app.path)
            && file.is_file()
            && !result.contains(&path)
        {
            result.push(path);
            if result.len() == 5 {
                break;
            }
        }
    }
    result
}

pub fn icon(path: &str, rt: &ID2D1RenderTarget) -> Result<ID2D1Bitmap> {
    unsafe {
        let h = if path == TRASH {
            let mut info = SHSTOCKICONINFO {
                cbSize: size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            SHGetStockIconInfo(SIID_RECYCLER, SHGSI_ICON, &mut info)?;
            info.hIcon
        } else {
            let mut info = SHFILEINFOW::default();
            if SHGetFileInfoW(
                &HSTRING::from(path),
                Default::default(),
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON,
            ) == 0
            {
                return Err(Error::new(E_FAIL, "Missing shell icon"));
            }
            info.hIcon
        };
        let result = (|| {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bitmap = wic.CreateBitmapFromHICON(h)?;
            let converted = wic.CreateFormatConverter()?;
            converted.Initialize(
                &bitmap,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )?;
            if path == TRASH {
                return rt.CreateBitmapFromWicBitmap(&converted, None);
            }
            let mut size = D2D_SIZE_U::default();
            converted.GetSize(&mut size.width, &mut size.height)?;
            if size.width > 256 || size.height > 256 {
                return Err(Error::new(E_FAIL, "Oversized icon"));
            }
            let stride = 4 * size.width;
            let mut pixels = vec![0u8; (stride * size.height) as usize];
            converted.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
            for [b, g, r, a] in pixels.as_chunks_mut::<4>().0 {
                let gray = (*b as u32 + 5 * (*g as u32) + 2 * (*r as u32)) / 8;
                let light = ((gray * 6 + *a as u32) / 6).min(*a as u32) as u8;
                *b = light;
                *g = light.saturating_sub(light / 40);
                *r = light.saturating_sub(light / 16);
            }
            rt.CreateBitmap(
                size,
                Some(pixels.as_ptr().cast()),
                stride,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )
        })();
        let _ = DestroyIcon(h);
        result
    }
}
