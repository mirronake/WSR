use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Order, View};
use crate::everything::{self, Item, Reply, Request, Trouble};
use crate::launch::How;
use crate::query::{self, Filter};
use crate::{apps, format};

const OFTEN: usize = 6;
const MOST_FILES: usize = 5000;

// The quick requests come first, so the best matches are known before the complete list arrives.
const STARTING: u32 = 0;
const CLEAN: u32 = 1;
const EXACT: u32 = 2;
const FULL: u32 = 3;
const PAGE: u32 = 4;
const STAGE_BITS: u32 = 3;

fn hash(item: &Item) -> u64 {
    let mut h = DefaultHasher::new();
    (&item.parent, &item.name).hash(&mut h);
    h.finish()
}

impl View {
    pub fn search(&mut self) -> Option<Request> {
        self.generation += 1;
        (self.menu, self.swapped, self.trouble, self.later) = Default::default();
        (self.waiting, self.stale) = (true, true);
        self.words = query::words(&self.edit.text);
        self.pending.clear();
        self.find_apps();
        (self.scroll, self.goal, self.selected) = (0.0, 0.0, 0);
        self.rebuild();
        self.first_request()
    }

    pub fn again(&mut self) -> Option<Request> {
        let (selected, scroll) = (self.selected, self.goal);
        let request = self.search();
        self.select(selected);
        self.scroll_to(scroll);
        request
    }

    pub(super) fn find_apps(&mut self) {
        let (apps, launches) = (&self.apps, &self.launches);
        if !self.edit.text.trim().is_empty() {
            self.found = apps::find(apps, &self.edit.text, |id| launches.count(id));
            return;
        }
        let opened = launches.top();
        let mut found: Vec<usize> =
            opened.iter().filter_map(|id| apps.iter().position(|a| a.id == *id)).take(OFTEN).collect();
        if self.filter == Filter::Apps {
            let rest: Vec<usize> = (0..apps.len()).filter(|i| !apps[*i].is_setting() && !found.contains(i)).collect();
            found.extend(rest);
        }
        self.found = found;
    }

    fn searched(&self) -> &str {
        self.swapped.as_deref().unwrap_or(&self.edit.text).trim()
    }

    fn ranked(&self) -> bool {
        self.order == Order::Best && !self.searched().is_empty()
    }

    pub fn everything_search(&self) -> String {
        query::full(self.searched(), self.filter)
    }

    fn first_request(&self) -> Option<Request> {
        if self.ranked() { self.request(STARTING).or_else(|| self.request(CLEAN)) } else { self.request(FULL) }
    }

    fn request(&self, stage: u32) -> Option<Request> {
        let (text, filter) = (self.searched(), self.filter);
        let (search, max) = match stage {
            STARTING => (query::starting(text, filter)?, 100),
            CLEAN => (query::clean(text, filter), 300),
            EXACT => (query::exact(text, filter), 100),
            _ if text.is_empty() => (query::recent(filter), 200),
            _ => (query::full(text, filter), 200),
        };
        let offset = if stage == PAGE { self.received } else { 0 };
        Some(Request { id: self.generation << STAGE_BITS | stage, search, sort: self.order.sort(), offset, max })
    }

    fn stage(&self, id: u32) -> Option<u32> {
        (id >> STAGE_BITS == self.generation).then_some(id & ((1 << STAGE_BITS) - 1))
    }

    pub fn receive(&mut self, id: u32, reply: Reply) -> Option<Request> {
        let stage = self.stage(id)?;
        if reply.total == 0 && self.trouble == Some(Trouble::Loading) {
            return None;
        }
        let count = reply.items.len() as u32;
        self.trouble = None;
        self.waiting = true;
        match stage {
            STARTING | CLEAN | EXACT => {
                self.pending.extend(reply.items);
                return self.request(match stage {
                    STARTING if reply.total <= count => CLEAN,
                    STARTING if self.searched().chars().count() >= 3 => EXACT,
                    _ => FULL,
                });
            }
            FULL => {
                if reply.total > 0 {
                    self.words = query::words(self.searched());
                } else if self.swapped.take().is_none()
                    && let Some(other) = query::other_layout(self.searched())
                {
                    self.swapped = Some(other);
                    self.pending.clear();
                    return self.first_request();
                }
                self.menu = None;
                (self.total, self.received) = (reply.total, count);
                self.known.clear();
                let mut files = std::mem::take(&mut self.pending);
                files.extend(reply.items);
                files.retain(|f| self.known.insert(hash(f)));
                if self.ranked() {
                    let now = format::now();
                    files.sort_by_cached_key(|f| -query::score(f, &self.words, now));
                }
                self.files = files;
            }
            _ => {
                self.received = reply.offset + count;
                self.files.extend(reply.items.into_iter().filter(|f| self.known.insert(hash(f))));
            }
        }
        (self.waiting, self.stale) = (false, false);
        self.rebuild();
        None
    }

    pub fn fail(&mut self, id: u32, trouble: Trouble) {
        let Some(stage) = self.stage(id) else { return };
        self.waiting = false;
        if stage == PAGE && trouble == Trouble::Silent {
            return;
        }
        self.not_installed = trouble == Trouble::NotRunning && everything::exe().is_none();
        self.trouble = Some(trouble);
        self.stale = false;
        (self.later, self.menu) = (None, None);
        self.files.clear();
        self.total = 0;
        self.rebuild();
    }

    pub fn more(&mut self) -> Option<Request> {
        let near = self.goal + self.list().h * 2.0 > self.content();
        let all = self.received >= self.total || self.files.len() >= MOST_FILES;
        if !near || all || self.waiting || self.trouble.is_some() {
            return None;
        }
        self.waiting = true;
        self.request(PAGE)
    }

    pub fn open_later(&mut self, how: How) {
        if self.stale && self.selected == self.first() {
            self.later = Some(how);
        }
    }

    pub fn take_later(&mut self) -> Option<How> {
        if self.stale { None } else { self.later.take() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Pick;

    fn view() -> View {
        View::new()
    }

    fn reply(total: u32, names: &[&str]) -> Reply {
        let item = |n: &&str| Item { name: (*n).into(), parent: "D:\\x".into(), size: Some(1), ..Item::default() };
        Reply { total, offset: 0, items: names.iter().map(item).collect() }
    }

    fn answer(v: &mut View, mut next: Option<Request>, names: &[&str]) {
        while let Some(request) = next {
            next = v.receive(request.id, reply(names.len() as u32, names));
        }
    }

    fn ask(v: &mut View, text: &str) -> Option<Request> {
        v.edit.set(text);
        v.search()
    }

    fn answered(v: &mut View, text: &str, names: &[&str]) {
        let request = ask(v, text);
        answer(v, request, names);
    }

    fn picked(v: &View) -> Option<String> {
        v.pick().as_ref().map(Pick::id)
    }

    #[test]
    fn a_file_of_the_previous_search_is_never_opened() {
        let mut v = view();
        answered(&mut v, "one", &["one.txt", "one more.txt"]);
        assert_eq!(picked(&v).as_deref(), Some("D:\\x\\one.txt"));
        let mut next = ask(&mut v, "two");
        assert_eq!(picked(&v), None);
        v.open_later(How::Open);
        while let Some(request) = next {
            assert_eq!(v.take_later(), None);
            next = v.receive(request.id, reply(1, &["two.txt"]));
        }
        assert_eq!(v.take_later(), Some(How::Open));
        assert_eq!(v.take_later(), None);
        assert_eq!(picked(&v).as_deref(), Some("D:\\x\\two.txt"));
    }

    #[test]
    fn enter_is_forgotten_after_a_move_in_the_old_list() {
        let mut v = view();
        answered(&mut v, "one", &["one.txt", "one more.txt"]);
        let next = ask(&mut v, "two");
        v.walk(1);
        v.open_later(How::Open);
        answer(&mut v, next, &["two.txt"]);
        assert_eq!(v.take_later(), None);
    }

    #[test]
    fn a_lost_page_keeps_the_list() {
        let mut v = view();
        answered(&mut v, "one", &["one.txt", "one more.txt"]);
        let old = v.generation;
        v.fail(old << STAGE_BITS | PAGE, Trouble::Silent);
        assert!(picked(&v).is_some() && v.trouble.is_none());
        answered(&mut v, "two", &["two.txt"]);
        v.fail(old << STAGE_BITS | FULL, Trouble::Silent);
        assert!(picked(&v).is_some() && v.trouble.is_none());
    }

    #[test]
    fn a_late_answer_clears_the_trouble() {
        let mut v = view();
        let next = ask(&mut v, "three");
        v.fail(v.generation << STAGE_BITS | STARTING, Trouble::Silent);
        assert!(v.trouble.is_some());
        answer(&mut v, next, &["three.txt"]);
        assert!(picked(&v).is_some() && v.trouble.is_none());
    }

    #[test]
    fn an_empty_answer_while_the_index_loads_is_ignored() {
        let mut v = view();
        let first = ask(&mut v, "one").unwrap();
        v.fail(first.id, Trouble::Loading);
        assert!(v.receive(first.id, reply(0, &[])).is_none());
        assert_eq!(v.trouble, Some(Trouble::Loading));
        let again = v.again();
        answer(&mut v, again, &["one.txt"]);
        assert!(picked(&v).is_some() && v.trouble.is_none());
    }

    #[test]
    fn many_names_with_the_same_start_ask_for_the_exact_one() {
        let mut v = view();
        let first = ask(&mut v, "readme").unwrap();
        let second = v.receive(first.id, reply(5000, &["readme-new.txt"])).unwrap();
        assert!(second.search.contains("wfn:\"readme\""));
        let third = v.receive(second.id, reply(1, &["readme.md"])).unwrap();
        assert!(v.receive(third.id, reply(5000, &["readme-new.txt"])).is_none());
        assert_eq!(picked(&v).as_deref(), Some("D:\\x\\readme.md"));
    }

    #[test]
    fn nothing_found_tries_the_other_keyboard_layout() {
        let mut v = view();
        let mut next = ask(&mut v, "ghbdtn");
        while !next.as_ref().unwrap().search.contains("привет") {
            next = v.receive(next.unwrap().id, reply(0, &[]));
        }
        answer(&mut v, next, &["привет.txt"]);
        assert_eq!(picked(&v).as_deref(), Some("D:\\x\\привет.txt"));
        assert_eq!(v.everything_search(), "привет");
    }
}
