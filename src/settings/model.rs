use std::{fs, io, path::Path};

pub const NAMES: [&str; 10] = [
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
    (0..NAMES.len())
        .filter(|&i| q.is_empty() || label(i).to_lowercase().contains(&q))
        .enumerate()
        .map(|(n, i)| {
            let gap = if q.is_empty() {
                match i {
                    6 | 7 => 13,
                    8 => 26,
                    9 => 38,
                    _ => 0,
                }
            } else {
                0
            };
            (i, 96 + 32 * n as i32 + gap)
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

pub fn row(x: i32, y: i32, count: usize) -> Option<usize> {
    if !(252..720).contains(&x) || y < 221 {
        return None;
    }
    let i = ((y - 221) / 37) as usize;
    (i < count).then_some(i)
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
        assert_eq!(Prefs::parse("reopen=1\nresume=10").resume, None);
    }

    #[test]
    fn volume_indicator_is_opt_in() {
        assert!(!Prefs::parse("language=fr").volume);
        assert!(Prefs::parse("volume=1").volume);
    }

    #[test]
    fn sidebar_keeps_group_gaps_and_filters_without_changing_page_ids() {
        let all = pages("", |i| NAMES[i]);
        assert_eq!(all[0], (0, 96));
        assert_eq!(all[6], (6, 301));
        assert_eq!(all[9], (9, 422));
        assert_eq!(pages("ДОК", |_| "Док")[9], (9, 384));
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
        n.visit(10);
        assert_eq!(n.page, 4);
    }
}
#[test]
fn row_edges() {
    assert_eq!(row(261, 221, 3), Some(0));
    assert_eq!(row(300, 220, 3), None);
    assert_eq!(row(300, 332, 3), None);
    assert_eq!(row(721, 222, 3), None);
}
