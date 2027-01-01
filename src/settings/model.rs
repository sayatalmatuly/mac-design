use std::{fs, io, path::Path};

pub const NAMES: [&str; 17] = [
    "Основные",
    "Оформление",
    "Рабочий стол и Dock",
    "Строка меню",
    "Поиск",
    "Диктовка",
    "Уведомления",
    "Обмен",
    "О программе",
    "AirPods",
    "Wi-Fi",
    "Bluetooth",
    "Сеть и Интернет",
    "Питание и батарея",
    "Универсальный доступ",
    "Экран",
    "Обои",
];
pub const LANGUAGES: [&str; 3] = ["Русский", "English", "Français"];
const CODES: [&str; 3] = ["ru", "en", "fr"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefs {
    pub language: usize,
    pub eco: bool,
    pub collapsed: bool,
    pub volume: bool,
    pub previews: bool,
    pub no_hotkey: bool,
    pub reopen: bool,
    pub resume: Option<usize>,
}

impl Prefs {
    pub fn parse(source: &str) -> Self {
        let mut p = Self::default();
        for (key, value) in source.lines().filter_map(|s| s.split_once('=')) {
            match key {
                "language" => p.language = CODES.iter().position(|s| *s == value).unwrap_or(0),
                "eco" => p.eco = value == "1",
                "collapsed" => p.collapsed = value == "1",
                "volume" => p.volume = value == "1",
                "previews" => p.previews = value == "1",
                "no_hotkey" => p.no_hotkey = value == "1",
                "reopen" => p.reopen = value == "1",
                "resume" => p.resume = value.parse().ok().filter(|i| *i < NAMES.len()),
                _ => {}
            }
        }
        if !p.reopen {
            p.resume = None;
        }
        p
    }

    fn encode(self) -> String {
        let mut s = format!(
            "language={}\neco={}\ncollapsed={}\nvolume={}\npreviews={}\nno_hotkey={}\nreopen={}\n",
            CODES[self.language],
            self.eco as u8,
            self.collapsed as u8,
            self.volume as u8,
            self.previews as u8,
            self.no_hotkey as u8,
            self.reopen as u8
        );
        if self.reopen
            && let Some(i) = self.resume
        {
            s.push_str(&format!("resume={i}\n"));
        }
        s
    }

    pub fn save(self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, self.encode())?;
        fs::rename(tmp, path)
    }
}

pub fn pages(query: &str, label: impl Fn(usize) -> &'static str) -> Vec<(usize, i32)> {
    let q = query.trim().to_lowercase();
    // Page IDs are persisted in settings.ini, independently of sidebar order.
    [10, 11, 12, 13, 0, 14, 1, 3, 2, 15, 4, 16, 6, 5, 7, 9, 8]
        .into_iter()
        .filter(|&i| q.is_empty() || label(i).to_lowercase().contains(&q))
        .enumerate()
        .map(|(n, i)| {
            let gaps = if q.is_empty() {
                [4, 12, 15].into_iter().filter(|&start| n >= start).count()
            } else {
                0
            };
            (i, 96 + 28 * n as i32 + 10 * gaps as i32)
        })
        .collect()
}

#[derive(Default)]
pub struct Navigation {
    pub page: usize,
    pub previous: Vec<usize>,
    pub next: Vec<usize>,
}

impl Navigation {
    pub fn visit(&mut self, page: usize) {
        if page != self.page && page < NAMES.len() {
            if self.previous.len() == 64 {
                self.previous.remove(0);
            }
            self.previous.push(self.page);
            self.page = page;
            self.next.clear();
        }
    }
    pub fn back(&mut self) {
        if let Some(i) = self.previous.pop() {
            self.next.push(self.page);
            self.page = i;
        }
    }
    pub fn forward(&mut self) {
        if let Some(i) = self.next.pop() {
            self.previous.push(self.page);
            self.page = i;
        }
    }
}

pub const ROW_HEIGHT: i32 = 46;
pub fn row_top(i: usize) -> i32 {
    104 + i as i32 * ROW_HEIGHT + (i / 3) as i32 * 56
}

pub fn row(x: i32, y: i32, count: usize) -> Option<usize> {
    if !(252..720).contains(&x) {
        return None;
    }
    (0..count).find(|&i| (row_top(i)..row_top(i) + ROW_HEIGHT).contains(&y))
}

pub type Summary = (usize, Vec<(String, usize)>);

pub fn group_notifications(names: impl IntoIterator<Item = String>) -> Summary {
    let mut counts = std::collections::BTreeMap::new();
    let mut total = 0;
    for name in names {
        *counts.entry(name).or_default() += 1;
        total += 1;
    }
    let mut groups: Vec<_> = counts.into_iter().collect();
    groups.sort_by_key(|item| std::cmp::Reverse(item.1));
    groups.truncate(5);
    (total, groups)
}

#[test]
fn notification_groups_keep_total_and_rank_ties_by_name() {
    let summary = group_notifications(["B", "C", "A", "B", "D", "E", "F"].map(String::from));
    assert_eq!(summary.0, 7);
    assert_eq!(summary.1.len(), 5);
    assert_eq!(summary.1[0], ("B".into(), 2));
    assert_eq!(summary.1[1], ("A".into(), 1));
    assert!(group_notifications([]).1.is_empty());
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_roundtrip_and_reject_unknown_values() {
        let p = Prefs {
            language: 2,
            eco: true,
            collapsed: true,
            volume: true,
            previews: true,
            no_hotkey: true,
            reopen: true,
            resume: Some(9),
        };
        assert_eq!(Prefs::parse(&p.encode()), p);
        assert_eq!(
            Prefs::parse("language=xx\nresume=99\neco=0\nfoo=1"),
            Prefs::default()
        );
        assert_eq!(Prefs::parse("resume=2").resume, None);
        assert_eq!(Prefs::parse("reopen=1\nresume=99").resume, None);
    }

    #[test]
    fn volume_indicator_is_opt_in() {
        assert!(!Prefs::parse("language=fr").volume);
        assert!(Prefs::parse("volume=1").volume);
    }

    #[test]
    fn sidebar_keeps_group_gaps_and_filters_without_changing_page_ids() {
        let all = pages("", |i| NAMES[i]);
        assert_eq!(all[0], (10, 96));
        assert_eq!(all[4], (0, 218));
        assert_eq!(all.len(), NAMES.len());
        assert!(all.last().unwrap().1 + 28 <= 610);
        let mut ids: Vec<_> = all.iter().map(|p| p.0).collect();
        ids.sort();
        assert_eq!(ids, (0..NAMES.len()).collect::<Vec<_>>());
        assert_eq!(pages("ПОИСК", |i| NAMES[i]), vec![(4, 96)]);
        assert!(pages("xxx", |i| NAMES[i]).is_empty());
    }

    #[test]
    fn navigation_clears_forward_branch_and_obeys_limits() {
        let mut n = Navigation::default();
        n.back();
        n.visit(1);
        n.visit(2);
        n.back();
        assert_eq!(n.page, 1);
        n.forward();
        assert_eq!(n.page, 2);
        n.back();
        n.visit(4);
        n.forward();
        assert_eq!(n.page, 4);
        n.visit(NAMES.len());
        assert_eq!(n.page, 4);
    }
}
#[test]
fn row_edges() {
    assert_eq!(row(261, 104, 7), Some(0));
    assert_eq!(row(300, 103, 7), None);
    assert_eq!(row(300, 241, 7), Some(2));
    assert_eq!(row(300, 242, 7), None);
    assert_eq!(row(300, 298, 7), Some(3));
    assert_eq!(row(721, 298, 7), None);
    assert_eq!(row(300, 298, 3), None);
}
