use std::cell::Cell;

#[derive(Default, Clone, Debug)]
pub struct Edit {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
}

fn continues(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{483}'..='\u{489}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}'
        | '\u{200D}' | '\u{FE00}'..='\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}')
}

fn after(text: &str, at: usize) -> usize {
    let flag = |c: char| matches!(c, '\u{1F1E6}'..='\u{1F1FF}');
    let mut chars = text[at..].char_indices();
    let Some((_, mut last)) = chars.next() else { return at };
    let mut pair = flag(last);
    for (i, c) in chars {
        if !(continues(c) || last == '\u{200D}' || pair && flag(c)) {
            return at + i;
        }
        (pair, last) = (false, c);
    }
    text.len()
}

fn before(text: &str, at: usize) -> usize {
    let mut start = 0;
    loop {
        let next = after(text, start);
        if next >= at {
            return start;
        }
        start = next;
    }
}

pub fn glue(unit: u16) -> Option<String> {
    thread_local! { static HIGH: Cell<u16> = const { Cell::new(0) }; }
    if (0xD800..0xDC00).contains(&unit) {
        HIGH.set(unit);
        return Some(String::new());
    }
    let text = if (0xDC00..0xE000).contains(&unit) {
        String::from_utf16(&[HIGH.take(), unit])
    } else {
        String::from_utf16(&[unit])
    }
    .ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Char,
    Word,
    All,
}

impl Edit {
    pub fn selection(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }

    pub fn set(&mut self, text: &str) {
        self.text = text.to_owned();
        self.caret = text.len();
        self.anchor = self.caret;
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }

    pub fn insert(&mut self, text: &str) {
        const LIMIT: usize = 1000;
        let text: String =
            text.trim_matches(['\r', '\n']).chars().map(|c| if c.is_control() { ' ' } else { c }).take(LIMIT).collect();
        let range = self.selection();
        self.text.replace_range(range.clone(), &text);
        self.caret = range.start + text.len();
        self.anchor = self.caret;
    }

    fn target(&self, step: Step, forward: bool) -> usize {
        let at = self.caret;
        let letter = |c: char| !c.is_whitespace();
        match (step, forward) {
            (Step::All, true) => self.text.len(),
            (Step::All, false) => 0,
            (Step::Char, true) => after(&self.text, at),
            (Step::Char, false) => before(&self.text, at),
            (Step::Word, true) => self.text.len() - self.text[at..].trim_start_matches(letter).trim_start().len(),
            (Step::Word, false) => self.text[..at].trim_end().trim_end_matches(letter).len(),
        }
    }

    pub fn step(&mut self, step: Step, forward: bool, select: bool) {
        if !select && step == Step::Char && self.caret != self.anchor {
            let range = self.selection();
            self.caret = if forward { range.end } else { range.start };
        } else {
            self.caret = self.target(step, forward);
        }
        if !select {
            self.anchor = self.caret;
        }
    }

    pub fn delete(&mut self, step: Step, forward: bool) {
        if self.caret == self.anchor {
            self.caret = self.target(step, forward);
        }
        self.insert("");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_over_whole_characters() {
        for sign in ["и\u{306}", "🇺🇦", "👨\u{200D}👩\u{200D}👧", "👍🏽", "ё", "x"] {
            let mut e = Edit::default();
            e.insert(&format!("a{sign}b"));
            e.step(Step::Char, false, false);
            e.step(Step::Char, false, false);
            assert_eq!(e.caret, 1, "{sign}");
            e.delete(Step::Char, true);
            assert_eq!(e.text, "ab", "{sign}");
        }
        let mut e = Edit::default();
        e.delete(Step::Char, false);
        e.delete(Step::Char, true);
        e.insert("🇺🇦🇺🇦");
        e.delete(Step::Char, false);
        assert_eq!(e.text, "🇺🇦");
    }

    #[test]
    fn words_and_letters() {
        let mut e = Edit::default();
        e.insert("мой отчёт 42");
        e.delete(Step::Word, false);
        assert_eq!(e.text, "мой отчёт ");
        e.step(Step::Word, false, false);
        assert_eq!(e.caret, "мой ".len());
        e.step(Step::All, false, false);
        e.step(Step::Word, true, false);
        assert_eq!(e.caret, "мой ".len());
        e.delete(Step::Char, false);
        assert_eq!(e.text, "мойотчёт ");
        e.select_all();
        e.insert("a\r\nb\n");
        assert_eq!((e.text.as_str(), e.caret), ("a  b", 4));
        e.step(Step::All, false, true);
        assert_eq!(e.selected(), "a  b");
        e.step(Step::Char, true, false);
        assert_eq!(e.caret, 4);
    }
}
