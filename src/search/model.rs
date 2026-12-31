pub const VISIBLE: usize = 6;

pub fn rank(name: &str, query: &str) -> Option<u8> {
    let name = name.to_lowercase();
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if query.split_whitespace().all(|term| name.contains(term)) {
        Some(2)
    } else {
        None
    }
}

pub fn file_filter(query: &str) -> String {
    query
        .split(|c: char| c == '"' || c.is_whitespace())
        .filter(|term| !term.is_empty())
        .map(|term| format!(r#"System.FileName:~="{term}""#))
        .collect::<Vec<_>>()
        .join(" AND ")
}

pub fn selection(index: usize, first: usize, delta: i32, count: usize) -> (usize, usize) {
    if count == 0 {
        return (0, 0);
    }
    let index = (index as i32 + delta).rem_euclid(count as i32) as usize;
    (
        index,
        first.clamp((index + 1).saturating_sub(VISIBLE), index),
    )
}

#[derive(Default)]
pub struct Input {
    pub text: String,
    pub caret: usize,
    pub select_all: bool,
}

impl Input {
    pub fn insert(&mut self, s: &str) {
        if self.select_all {
            *self = Self::default();
        }
        let added: String = s
            .chars()
            .filter(|ch| !ch.is_control())
            .take(128 - self.text.chars().count())
            .collect();
        self.text.insert_str(self.caret, &added);
        self.caret += added.len();
    }

    pub fn left(&mut self) {
        self.caret = self.text[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |p| p.0);
    }

    pub fn right(&mut self) {
        self.caret += self.text[self.caret..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
    }

    pub fn backspace(&mut self) {
        if self.select_all {
            *self = Self::default();
        } else if self.caret > 0 {
            self.left();
            self.text.remove(self.caret);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_exact_then_prefix_then_other_words() {
        assert_eq!(rank("Звук", "звук"), Some(0));
        assert_eq!(rank("Звуковые устройства", "звук"), Some(1));
        assert_eq!(rank("Вывод звука", "звук"), Some(2));
        assert_eq!(rank("Вывод звука", "зв вы"), Some(2));
        assert_eq!(rank("Вывод", "вы звук"), None);
    }

    #[test]
    fn file_filter_limits_syntax_to_literal_terms() {
        assert_eq!(
            file_filter(r#"foo" OR kind:video"#),
            r#"System.FileName:~="foo" AND System.FileName:~="OR" AND System.FileName:~="kind:video""#
        );
        assert_eq!(file_filter("   \" "), "");
    }

    #[test]
    fn selection_stays_visible_at_both_ends() {
        assert_eq!(selection(0, 0, -1, 0), (0, 0));
        assert_eq!(selection(0, 0, -1, 10), (9, 4));
        assert_eq!(selection(9, 4, 1, 10), (0, 0));
        assert_eq!(selection(2, 2, -1, 10), (1, 1));
    }

    #[test]
    fn text_editing_keeps_unicode_boundaries() {
        let mut input = Input::default();
        input.insert("Ёж🌙");
        input.backspace();
        assert_eq!(input.text, "Ёж");
        input.left();
        input.insert("а");
        assert_eq!(input.text, "Ёаж");
        input.select_all = true;
        input.insert("новый");
        assert_eq!(input.text, "новый");
        input.insert(&"a".repeat(500));
        assert_eq!(input.text.chars().count(), 128);
    }
}
