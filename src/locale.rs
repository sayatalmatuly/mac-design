use std::sync::atomic::{AtomicUsize, Ordering};
static LANGUAGE: AtomicUsize = AtomicUsize::new(0);

pub fn set(i: usize) {
    LANGUAGE.store(i, Ordering::Relaxed);
}
pub fn current() -> usize {
    LANGUAGE.load(Ordering::Relaxed)
}

pub fn tr(key: &str) -> &str {
    let language = current();
    if language == 0 {
        return key;
    }
    let (en, fr) = match key {
        "Настройки glasshell" => ("glasshell Settings", "Réglages de glasshell"),
        "Универсальный доступ" => ("Accessibility", "Accessibilité"),
        "Установить обои Tide" => {
            ("Set Tide as wallpaper", "Définir le fond d’écran Tide")
        }
        "Обои" => ("Wallpaper", "Fond d’écran"),
        "Оперативная память" => ("Memory", "Mémoire"),
        "Сведения о системе" => ("System information", "Informations système"),
        "Основной дисплей" => ("Main display", "Écran principal"),
        "Параметры графики" => ("Graphics settings", "Réglages graphiques"),
        "Свободно на системном диске" => {
            ("System drive available", "Espace disponible")
        }
        "Известные сети" => ("Known networks", "Réseaux connus"),
        "Мобильный хот-спот" => ("Mobile hotspot", "Point d’accès mobile"),
        "Прокси" => ("Proxy", "Proxy"),
        "Экономия заряда" => ("Battery saver", "Économiseur de batterie"),
        "Размер текста" => ("Text size", "Taille du texte"),
        "Экранная лупа" => ("Magnifier", "Loupe"),
        "Экран блокировки" => ("Lock screen", "Écran de verrouillage"),
        "Система" => ("System", "Système"),
        "Приложения и хранилище" => ("Apps & storage", "Apps et stockage"),
        "Дополнительно" => ("Advanced", "Avancé"),
        "Об этом компьютере" => ("About This PC", "À propos de ce PC"),
        "Недавние документы" => ("Recent Items", "Éléments récents"),
        "Диспетчер задач" => ("Task Manager", "Gestionnaire des tâches"),
        "Питание…" => ("Power…", "Alimentation…"),
        "Заблокировать экран" => ("Lock Screen", "Verrouiller l’écran"),
        "Основные" => ("General", "Général"),
        "Оформление" => ("Appearance", "Apparence"),
        "Рабочий стол и Dock" => ("Desktop & Dock", "Bureau et Dock"),
        "Строка меню" => ("Menu Bar", "Barre des menus"),
        "Поиск" => ("Search", "Recherche"),
        "Диктовка" => ("Dictation", "Dictée"),
        "Уведомления" => ("Notifications", "Notifications"),
        "Обмен" => ("Sharing", "Partage"),
        "О программе" => ("About", "À propos"),
        "Управление автозапуском и основными параметрами Dock." => {
            (
                "Manage startup and basic Dock settings.",
                "Gérez le démarrage et les réglages de base du Dock.",
            )
        }
        "Режим стекла и оформление Windows." => (
            "Glass mode and Windows appearance.",
            "Mode de verre et apparence de Windows.",
        ),
        "Поведение Dock и фон рабочего стола." => (
            "Dock behavior and desktop background.",
            "Comportement du Dock et fond du bureau.",
        ),
        "Видимость дополнительных значков." => (
            "Control additional menu bar icons.",
            "Affichage des icônes supplémentaires.",
        ),
        "Горячая клавиша и параметры поиска." => (
            "Shortcut and search settings.",
            "Raccourci et options de recherche.",
        ),
        "Выберите поле ввода и нажмите Win+H." => (
            "Select a text field and press Win+H.",
            "Sélectionnez un champ et appuyez sur Win+H.",
        ),
        "Управление уведомлениями Windows." => (
            "Manage Windows notifications.",
            "Gérez les notifications Windows.",
        ),
        "Обмен файлами с устройствами поблизости." => (
            "Share files with nearby devices.",
            "Partagez des fichiers avec les appareils à proximité.",
        ),
        "Оболочка для Windows 11." => (
            "Desktop shell for Windows 11.",
            "Interface de bureau pour Windows 11.",
        ),
        "Подключение наушников и выбор аудиовыхода." => (
            "Connect headphones and choose audio output.",
            "Connexion des écouteurs et choix de la sortie audio.",
        ),
        "Язык" => ("Language", "Langue"),
        "Открывать при запуске Windows" => {
            ("Open at Windows startup", "Ouvrir au démarrage de Windows")
        }
        "Снова открывать окно настроек при входе" => (
            "Reopen settings at sign-in",
            "Rouvrir les réglages à la connexion",
        ),
        "Живое стекло" => ("Live glass", "Verre dynamique"),
        "Цвета Windows" => ("Windows colors", "Couleurs Windows"),
        "Контрастные темы" => ("Contrast themes", "Thèmes de contraste"),
        "Скрывать Dock автоматически" => (
            "Automatically hide the Dock",
            "Masquer automatiquement le Dock",
        ),
        "Скрывать дополнительные значки" => {
            ("Hide extra icons", "Masquer les icônes supplémentaires")
        }
        "Превью окна при наведении" => (
            "Show window preview on hover",
            "Afficher un aperçu au survol",
        ),
        "Показывать громкость в процентах" => (
            "Show volume percentage",
            "Afficher le volume en pourcentage",
        ),
        "Раскладки клавиатуры" => {
            ("Keyboard layouts", "Dispositions du clavier")
        }
        "Поиск по Alt+Space" => ("Search with Alt+Space", "Recherche avec Alt+Space"),
        "Разрешения поиска" => ("Search permissions", "Autorisations de recherche"),
        "Запустить диктовку" => {
            ("Start voice typing", "Démarrer la saisie vocale")
        }
        "Доступ к микрофону" => ("Microphone access", "Accès au microphone"),
        "Распознавание речи" => ("Speech recognition", "Reconnaissance vocale"),
        "Уведомления Windows" => ("Windows notifications", "Notifications Windows"),
        "Левый" => ("Left", "Gauche"),
        "Правый" => ("Right", "Droit"),
        "Кейс" => ("Case", "Boîtier"),
        "Рядом по BLE" => ("Nearby via BLE", "À proximité via BLE"),
        "Заряд AirPods" => ("AirPods battery", "Batterie des AirPods"),
        "Поиск 20 с · Откройте кейс рядом с ПК" => (
            "Scanning for 20 s · Open the case near your PC",
            "Recherche de 20 s · Ouvrez le boîtier près du PC",
        ),
        "Сигнал AirPods не найден" => {
            ("No AirPods signal found", "Aucun signal AirPods détecté")
        }
        "Bluetooth LE недоступен" => {
            ("Bluetooth LE unavailable", "Bluetooth LE indisponible")
        }
        "Повторить поиск BLE" => ("Scan again via BLE", "Relancer la recherche BLE"),
        "Центр уведомлений" => ("Notification center", "Centre de notifications"),
        "Обновить сводку" => ("Refresh summary", "Actualiser le résumé"),
        "Всего уведомлений" => ("Total notifications", "Total des notifications"),
        "Другие" => ("Other", "Autres"),
        "Сводка недоступна. Проверьте запуск из пакета и доступ." => {
            (
                "Summary unavailable. Check package activation and permissions.",
                "Résumé indisponible. Vérifiez le lancement du paquet et les autorisations.",
            )
        }
        "Обмен с устройствами" => ("Nearby sharing", "Partage de proximité"),
        "Связь с телефоном" => ("Phone Link", "Mobile connecté"),
        "Версия" => ("Version", "Version"),
        "Папка настроек" => ("Settings folder", "Dossier des réglages"),
        "Аудиовыход Windows" => ("Windows audio output", "Sortie audio Windows"),
        "Не обнаружены" => ("Not detected", "Non détectés"),
        "Нет совпадений" => ("No matches", "Aucun résultat"),
        "Не удалось применить настройку" => (
            "Could not apply setting",
            "Impossible d’appliquer le réglage",
        ),
        "Alt+Space занят" => ("Alt+Space is unavailable", "Alt+Space est indisponible"),
        "Режим Live недоступен" => {
            ("Live mode unavailable", "Mode Live indisponible")
        }
        "Рабочий стол" => ("Desktop", "Bureau"),
        "Файл" => ("File", "Fichier"),
        "Правка" => ("Edit", "Édition"),
        "Вид" => ("View", "Affichage"),
        "Окно" => ("Window", "Fenêtre"),
        "Параметры Windows" => ("Windows Settings", "Paramètres Windows"),
        "Выйти из glasshell" => ("Quit glasshell", "Quitter glasshell"),
        "Новое окно" => ("New window", "Nouvelle fenêtre"),
        "Закрыть окно" => ("Close window", "Fermer la fenêtre"),
        "Открыть Проводник" => ("Open File Explorer", "Ouvrir l’Explorateur"),
        "Отменить" => ("Undo", "Annuler"),
        "Вырезать" => ("Cut", "Couper"),
        "Копировать" => ("Copy", "Copier"),
        "Вставить" => ("Paste", "Coller"),
        "Недоступно" => ("Unavailable", "Indisponible"),
        "Восстановить" => ("Restore", "Restaurer"),
        "Развернуть" => ("Maximize", "Agrandir"),
        "Параметры дисплея" => ("Display settings", "Paramètres d’affichage"),
        "Свернуть" => ("Minimize", "Réduire"),
        "Нет окон" => ("No windows", "Aucune fenêtre"),
        "Параметры языка" => ("Language settings", "Paramètres de langue"),
        "Открепить" => ("Unpin", "Détacher"),
        "Закрепить" => ("Pin", "Épingler"),
        "Нет недавних файлов" => ("No recent files", "Aucun fichier récent"),
        "Недавние файлы" => ("Recent files", "Fichiers récents"),
        "Открыть загрузки" => ("Open Downloads", "Ouvrir les téléchargements"),
        "Открыть корзину" => ("Open Recycle Bin", "Ouvrir la Corbeille"),
        "Всегда показывать Dock" => {
            ("Always show Dock", "Toujours afficher le Dock")
        }
        "Перейти на обои (Eco)" => {
            ("Use wallpaper (Eco)", "Utiliser le fond d’écran (Eco)")
        }
        "Включить живое стекло" => {
            ("Use live glass", "Activer le verre dynamique")
        }
        "Параметры экрана" => ("Display settings", "Affichage"),
        "Проецирование" => ("Projection", "Projection"),
        "Снимок экрана" => ("Screenshot", "Capture d’écran"),
        "Запись экрана" => ("Screen recording", "Enregistrer l’écran"),
        "Фокусировка" => ("Focus", "Concentration"),
        "Яркость экрана" => ("Screen brightness", "Luminosité de l’écran"),
        "Включить / выкл. звук" => ("Mute / unmute", "Activer / couper le son"),
        "Громкость" => ("Volume", "Volume"),
        "Выбрать аудиовыход" => ("Audio output", "Sortie audio"),
        "Предыдущий трек" => ("Previous track", "Piste précédente"),
        "Пуск / пауза" => ("Play / pause", "Lecture / pause"),
        "Следующий трек" => ("Next track", "Piste suivante"),
        "Вкл." => ("On", "Activé"),
        "Выкл." => ("Off", "Désactivé"),
        "Поиск…" => ("Searching…", "Recherche…"),
        "Параметры" => ("Settings", "Paramètres"),
        "Воспроизведение" => ("Playback", "Lecture"),
        "Сейчас играет" => ("Now playing", "En lecture"),
        "Нет сеанса" => ("No session", "Aucune session"),
        "Яркость" => ("Brightness", "Luminosité"),
        "Звук" => ("Sound", "Son"),
        "Без звука" => ("Muted", "Muet"),
        "Все" => ("All", "Tout"),
        "Приложения" => ("Apps", "Applications"),
        "Файлы" => ("Files", "Fichiers"),
        "Буфер обмена" => ("Clipboard", "Presse-papiers"),
        "Экран" => ("Display", "Affichage"),
        "Bluetooth и устройства" => ("Bluetooth & devices", "Bluetooth et appareils"),
        "Цвета" => ("Colors", "Couleurs"),
        "Центр обновления Windows" => ("Windows Update", "Windows Update"),
        "Фон рабочего стола" => ("Desktop background", "Arrière-plan du bureau"),
        "Питание и батарея" => ("Power & battery", "Alimentation et batterie"),
        "Многозадачность" => ("Multitasking", "Multitâche"),
        "Память" => ("Storage", "Stockage"),
        "Установленные приложения" => {
            ("Installed apps", "Applications installées")
        }
        "Автозагрузка" => ("Startup apps", "Applications de démarrage"),
        "Приложения по умолчанию" => {
            ("Default apps", "Applications par défaut")
        }
        "Дата и время" => ("Date & time", "Date et heure"),
        "Язык и регион" => ("Language & region", "Langue et région"),
        "Мышь" => ("Mouse", "Souris"),
        "Клавиатура" => ("Keyboard", "Clavier"),
        "Принтеры и сканеры" => ("Printers & scanners", "Imprimantes et scanners"),
        "Сеть и Интернет" => ("Network & Internet", "Réseau et Internet"),
        "Поиск Windows" => ("Windows Search", "Recherche Windows"),
        "Учётные записи" => ("Accounts", "Comptes"),
        "Конфиденциальность и безопасность" => {
            ("Privacy & security", "Confidentialité et sécurité")
        }
        "О системе" => ("About this PC", "À propos de ce PC"),
        "Приложения недоступны" => {
            ("Apps unavailable", "Applications indisponibles")
        }
        "Индекс Windows недоступен" => {
            ("Windows index unavailable", "Index Windows indisponible")
        }
        "Буфер обмена недоступен" => {
            ("Clipboard unavailable", "Presse-papiers indisponible")
        }
        "Поиск недоступен" => ("Search unavailable", "Recherche indisponible"),
        "Не удалось открыть результат" => {
            ("Could not open result", "Impossible d’ouvrir le résultat")
        }
        "Сброс" => ("Clear", "Effacer"),
        "Ищем…" => ("Searching…", "Recherche…"),
        "Введите часть имени файла" => (
            "Enter part of a file name",
            "Saisissez une partie du nom du fichier",
        ),
        "В буфере нет доступного текста" => (
            "No clipboard text available",
            "Aucun texte dans le presse-papiers",
        ),
        "Ничего не найдено" => ("No results", "Aucun résultat"),
        "Alt+Space   ·   Открыть или закрыть" => (
            "Alt+Space   ·   Open or close",
            "Alt+Space   ·   Ouvrir ou fermer",
        ),
        "Alt+Space недоступен   ·   Используйте лупу" => (
            "Alt+Space unavailable   ·   Use the search icon",
            "Alt+Space indisponible   ·   Utilisez la loupe",
        ),
        "Enter   Открыть" => ("Enter   Open", "Entrée   Ouvrir"),
        "Текст из буфера и истории Windows" => (
            "Clipboard and Windows history",
            "Presse-papiers et historique Windows",
        ),
        "Enter   В буфер" => ("Enter   Copy", "Entrée   Copier"),
        "Приложение" => ("Application", "Application"),
        "История буфера" => ("Clipboard history", "Historique du presse-papiers"),
        "Сейчас в буфере" => ("Current clipboard", "Presse-papiers actuel"),
        "Tab   Разделы       ↑ ↓   Выбор" => (
            "Tab   Sections       ↑ ↓   Select",
            "Tab   Sections     ↑ ↓   Choix",
        ),
        _ => return key,
    };
    if language == 1 { en } else { fr }
}
