use super::model::{file_filter, rank};
use std::sync::mpsc::{self, Receiver, Sender};
use windows::{
    ApplicationModel::DataTransfer::{
        Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus, DataPackageView,
    },
    Storage::{Search::*, StorageFolder},
    Win32::{
        Foundation::*,
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
        System::{Com::CoTaskMemFree, WinRT::*},
        UI::{Shell::*, WindowsAndMessaging::PostMessageW},
    },
    core::{Error, HSTRING, Result},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    All,
    App,
    File,
    Setting,
    Clip,
}
use Kind::*;

pub const TABS: [(Kind, &str); 5] = [
    (All, "Все"),
    (App, "Приложения"),
    (File, "Файлы"),
    (Setting, "Параметры"),
    (Clip, "Буфер обмена"),
];
pub const UPDATED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 9;

#[derive(Clone)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub target: String,
    pub clip: Option<ClipboardHistoryItem>,
}

impl Item {
    pub fn new(kind: Kind, name: String, target: String) -> Self {
        Self {
            kind,
            name,
            target,
            clip: None,
        }
    }
}

const SETTINGS: &[(&str, &str, &str)] = &[
    (
        "Экран",
        "display",
        "яркость разрешение масштаб монитор brightness",
    ),
    ("Звук", "sound", "громкость микрофон наушники volume"),
    ("Bluetooth и устройства", "bluetooth", "блютуз"),
    ("Wi-Fi", "network-wifi", "сеть интернет wifi вайфай"),
    (
        "Цвета",
        "personalization-colors",
        "персонализация тёмная темная тема dark mode",
    ),
    (
        "Центр обновления Windows",
        "windowsupdate",
        "update обновления",
    ),
    (
        "Фон рабочего стола",
        "personalization-background",
        "обои wallpaper",
    ),
    ("Питание и батарея", "powersleep", "аккумулятор сон power"),
    ("Уведомления", "notifications", "оповещения"),
    ("Многозадачность", "multitasking", "окна"),
    ("Память", "storagesense", "хранилище место диск storage"),
    (
        "Установленные приложения",
        "appsfeatures",
        "удалить programs",
    ),
    ("Автозагрузка", "startupapps", "запуск"),
    ("Приложения по умолчанию", "defaultapps", "браузер"),
    ("Дата и время", "dateandtime", "часы timezone"),
    ("Язык и регион", "regionlanguage", "раскладка language"),
    ("Мышь", "mousetouchpad", "mouse"),
    ("Клавиатура", "easeofaccess-keyboard", "keyboard"),
    ("Принтеры и сканеры", "printers", "печать"),
    ("Сеть и Интернет", "network", "ethernet соединение"),
    ("VPN", "network-vpn", ""),
    ("Буфер обмена", "clipboard", "история clipboard"),
    (
        "Поиск Windows",
        "cortana-windowssearch",
        "индексирование файлов",
    ),
    ("Учётные записи", "yourinfo", "пользователь профиль"),
    ("Конфиденциальность и безопасность", "privacy", "privacy"),
    ("О системе", "about", "компьютер версия windows"),
    ("Параметры Windows", "", "settings настройки"),
];

fn applications() -> Result<Vec<Item>> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut apps = vec![];
        let mut next = [None];
        loop {
            items.Next(&mut next, None)?;
            let Some(app) = next[0].take() else { break };
            let read = |kind| {
                let ptr = app.GetDisplayName(kind).ok()?;
                let s = ptr.to_string().ok();
                CoTaskMemFree(Some(ptr.0.cast()));
                s.filter(|v| !v.is_empty())
            };
            if let (Some(name), Some(id)) =
                (read(SIGDN_NORMALDISPLAY), read(SIGDN_PARENTRELATIVEPARSING))
            {
                apps.push(Item::new(App, name, format!(r"shell:AppsFolder\{id}")));
            }
        }
        apps.sort_by_cached_key(|app| app.name.to_lowercase());
        Ok(apps)
    }
}

fn indexed(root: &HSTRING, filter: &str) -> Result<Vec<Item>> {
    let folder = StorageFolder::GetFolderFromPathAsync(root)?.join()?;
    let options = QueryOptions::new()?;
    options.SetFolderDepth(FolderDepth::Deep)?;
    options.SetIndexerOption(IndexerOption::OnlyUseIndexer)?;
    options.SetApplicationSearchFilter(&HSTRING::from(filter))?;
    let results = folder
        .CreateFileQueryWithOptions(&options)?
        .GetFilesAsync(0, 32)?
        .join()?;
    Ok(results
        .into_iter()
        .filter_map(|file| {
            let path = file.Path().ok()?.to_string_lossy();
            let name = file.Name().ok()?.to_string_lossy();
            (!path.is_empty()).then(|| Item::new(File, name, path))
        })
        .collect())
}

fn files(query: &str) -> Result<Vec<Item>> {
    let filter = file_filter(query);
    if filter.is_empty() {
        return Ok(vec![]);
    }
    let mut found = Vec::new();
    let drives = unsafe { GetLogicalDrives() };
    let mut available = false;
    for i in 0..26 {
        if drives & (1 << i) == 0 {
            continue;
        }
        let root = HSTRING::from(format!("{}:\\", (b'A' + i) as char));
        const DRIVE_FIXED: u32 = 3;
        if unsafe { GetDriveTypeW(&root) } != DRIVE_FIXED {
            continue;
        }
        if let Ok(items) = indexed(&root, &filter) {
            available = true;
            found.extend(items);
        }
    }
    if !available {
        return Err(Error::from_hresult(E_FAIL));
    }
    Ok(found)
}

fn text(view: DataPackageView) -> Result<String> {
    let s = view.GetTextAsync()?.join()?;
    Ok(String::from_utf16_lossy(&s[..s.len().min(4096)]))
}

fn clips() -> Result<Vec<Item>> {
    let mut items = Vec::new();
    if let Ok(s) = text(Clipboard::GetContent()?)
        && !s.trim().is_empty()
    {
        items.push(Item::new(Clip, s, String::new()));
    }
    if Clipboard::IsHistoryEnabled()? {
        let history = Clipboard::GetHistoryItemsAsync()?.join()?;
        if history.Status()? == ClipboardHistoryItemsResultStatus::Success {
            for entry in history.Items()?.into_iter().take(25) {
                if let Ok(s) = entry.Content().and_then(text)
                    && !s.trim().is_empty()
                    && !items.iter().any(|v| v.name == s)
                {
                    items.push(Item {
                        kind: Clip,
                        name: s,
                        target: String::new(),
                        clip: Some(entry),
                    });
                }
            }
        }
    }
    Ok(items)
}

pub struct Request {
    pub id: u64,
    pub kind: Kind,
    pub query: String,
    pub paste: bool,
}
pub struct Reply {
    pub id: u64,
    pub items: Vec<Item>,
    pub hint: &'static str,
    pub paste: Option<String>,
}

fn results(req: Request, apps: &mut Option<Result<Vec<Item>>>, pinned: &[Item]) -> Reply {
    let Request {
        id,
        kind,
        query,
        paste,
    } = req;
    if paste {
        let value = Clipboard::GetContent().and_then(text).unwrap_or_default();
        return Reply {
            id,
            items: vec![],
            hint: "",
            paste: Some(value),
        };
    }
    let q = query.trim().to_lowercase();
    let mut items = vec![];
    let mut hint = "";
    if kind == All && q.is_empty() {
        items.extend_from_slice(pinned);
    } else if matches!(kind, App | All) {
        match apps.get_or_insert_with(applications) {
            Ok(list) => items.extend(list.iter().filter(|x| rank(&x.name, &q).is_some()).cloned()),
            Err(_) => hint = crate::locale::tr("Приложения недоступны"),
        }
    }
    if matches!(kind, Setting | All) {
        for &(label, uri, aliases) in SETTINGS {
            let translated = crate::locale::tr(label);
            if rank(translated, &q).is_some()
                || rank(label, &q).is_some()
                || rank(&format!("{label} {aliases} {uri}"), &q).is_some()
            {
                items.push(Item::new(
                    Setting,
                    translated.to_owned(),
                    format!("ms-settings:{uri}"),
                ));
            }
        }
    }
    if matches!(kind, File | All) && !q.is_empty() {
        match files(&q) {
            Ok(entries) => items.extend(entries),
            Err(_) => hint = crate::locale::tr("Индекс Windows недоступен"),
        }
    }
    if kind == Clip {
        match clips() {
            Ok(list) => items.extend(list.into_iter().filter(|v| rank(&v.name, &q).is_some())),
            Err(_) => hint = crate::locale::tr("Буфер обмена недоступен"),
        }
    }
    if !q.is_empty() {
        items.sort_by_cached_key(|item| rank(&item.name, &q).unwrap_or(3));
    }
    Reply {
        id,
        items,
        hint,
        paste: None,
    }
}

pub fn start(hwnd: HWND, pinned: Vec<Item>) -> Result<(Sender<Request>, Receiver<Reply>)> {
    let (tx, requests) = mpsc::channel::<Request>();
    let (updates, rx) = mpsc::channel();
    let hwnd = hwnd.0 as isize;
    std::thread::Builder::new()
        .name("search".into())
        .spawn(move || unsafe {
            let init = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
            let mut apps = None;
            'requests: while let Ok(mut request) = requests.recv() {
                while !request.query.is_empty() {
                    match requests.recv_timeout(std::time::Duration::from_millis(125)) {
                        Ok(next) => request = next,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(_) => break 'requests,
                    }
                }
                let reply = if init {
                    results(request, &mut apps, &pinned)
                } else {
                    Reply {
                        id: request.id,
                        items: vec![],
                        hint: crate::locale::tr("Поиск недоступен"),
                        paste: None,
                    }
                };
                if updates.send(reply).is_err() {
                    break;
                }
                let _ = PostMessageW(Some(HWND(hwnd as _)), UPDATED, WPARAM(0), LPARAM(0));
            }
            drop(apps);
            if init {
                RoUninitialize()
            }
        })?;
    Ok((tx, rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_results_use_real_apps_and_skip_clipboard() {
        let pinned = [Item::new(App, "Блокнот".into(), "installed".into())];
        let reply = results(
            Request {
                id: 1,
                kind: All,
                query: String::new(),
                paste: false,
            },
            &mut None,
            &pinned,
        );
        assert_eq!(reply.items[0].target, "installed");
        assert!(reply.items.iter().all(|v| matches!(v.kind, App | Setting)));
    }

    #[test]
    fn settings_match_localized_names_and_aliases() {
        for q in ["ЗВУК", "volume", "громкость"] {
            let reply = results(
                Request {
                    id: 1,
                    kind: Setting,
                    query: q.into(),
                    paste: false,
                },
                &mut None,
                &[],
            );
            assert_eq!(reply.items[0].target, "ms-settings:sound");
        }
    }

    #[test]
    #[ignore = "requires the Windows Apps folder and an active Windows Search index containing text files"]
    fn desktop_sources() -> Result<()> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let package = windows::ApplicationModel::DataTransfer::DataPackage::new()?;
        package.SetText(&HSTRING::from("Тестовый текст"))?;
        assert_eq!(text(package.GetView()?)?, "Тестовый текст");
        let started = std::time::Instant::now();
        let apps = applications()?;
        println!("Apps {:?}", started.elapsed());
        assert!(!apps.is_empty());
        let resolvable = apps
            .iter()
            .filter(|v| unsafe {
                SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(&v.target), None)
                    .is_ok()
            })
            .count();
        println!("Resolved {resolvable} of {} app targets", apps.len());
        assert!(resolvable > apps.len() / 2);
        let started = std::time::Instant::now();
        let found = files(".txt")?;
        println!("Indexed files {:?}", started.elapsed());
        assert!(!found.is_empty());
        assert!(found.iter().all(|v| v.name.to_lowercase().contains(".txt")));
        unsafe { RoUninitialize() }
        Ok(())
    }
}
