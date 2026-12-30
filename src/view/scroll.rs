use super::{FOOTER, HEADER, LIST_TOP, ROW, View};
use crate::gfx::Rect;

const BELOW: f32 = 8.0;

#[derive(Clone, Copy)]
pub struct Drag {
    from: f32,
    start: f32,
    at: f32,
}

impl View {
    pub(super) fn list(&self) -> Rect {
        Rect::new(0.0, LIST_TOP, self.size.0, self.size.1 - LIST_TOP - FOOTER)
    }

    pub(super) fn content(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    fn max_scroll(&self) -> f32 {
        (self.content() + BELOW - self.list().h).max(0.0)
    }

    pub(super) fn scroll_to(&mut self, points: f32) {
        self.scroll = points.clamp(0.0, self.max_scroll());
        self.goal = self.scroll;
    }

    pub(super) fn keep_scroll(&mut self) {
        self.goal = self.goal.min(self.max_scroll());
        self.scroll = self.scroll.min(self.max_scroll());
        if let Some(drag) = &mut self.drag {
            (drag.from, drag.start) = (drag.at, self.scroll);
        }
    }

    pub(super) fn reveal(&mut self) {
        let Some(&top) = self.tops.get(self.selected) else { return };
        let from = if self.selected > 0 && !self.selectable(self.selected - 1) { top - HEADER } else { top };
        let h = self.list().h;
        self.goal = self.goal.min(from).max(top + ROW + 4.0 - h).clamp(0.0, self.max_scroll());
    }

    pub fn page(&self) -> i32 {
        ((self.list().h / ROW) as i32 - 1).max(1)
    }

    pub fn wheel(&mut self, notches: f32, lines: u32, at: (f32, f32)) {
        const LINE: f32 = 32.0;
        let notch = (lines as f32 * LINE).min(self.list().h);
        self.goal = (self.goal + notches * notch).clamp(0.0, self.max_scroll());
        self.rolled = Some(at);
    }

    pub fn glide(&mut self, smooth: bool) -> bool {
        let left = self.goal - self.scroll;
        if !smooth || left.abs() < 0.5 {
            self.scroll = self.goal;
            return false;
        }
        self.scroll += left * 0.38;
        true
    }

    // The rows move under a resting mouse, so what it points at is looked up again after each frame.
    pub fn follow(&mut self) -> bool {
        self.rolled.is_some_and(|at| self.mouse_at(at))
    }

    pub fn mouse_at(&mut self, at: (f32, f32)) -> bool {
        let changed = self.point_at(self.hit(at.0, at.1));
        if self.scroll != self.goal {
            self.rolled = Some(at);
        }
        changed
    }

    pub(super) fn thumb(&self) -> Option<Rect> {
        let (list, max) = (self.list(), self.max_scroll());
        if max == 0.0 {
            return None;
        }
        let h = (list.h * list.h / (max + list.h)).max(32.0);
        Some(Rect::new(list.right() - 10.0, list.y + (list.h - h) * (self.scroll / max), 10.0, h))
    }

    fn rate(&self, thumb: Rect) -> f32 {
        self.max_scroll() / (self.list().h - thumb.h).max(1.0)
    }

    pub fn grab(&mut self, y: f32) {
        let Some(thumb) = self.thumb() else { return };
        if y < thumb.y || y > thumb.bottom() {
            self.scroll_to((y - self.list().y - thumb.h / 2.0) * self.rate(thumb));
        }
        self.drag = Some(Drag { from: y, start: self.scroll, at: y });
    }

    pub fn drag_to(&mut self, y: f32) {
        let (Some(drag), Some(thumb)) = (self.drag, self.thumb()) else { return };
        self.drag = Some(Drag { at: y, ..drag });
        self.scroll_to(drag.start + (y - drag.from) * self.rate(thumb));
    }

    pub fn release(&mut self) {
        self.drag = None;
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use crate::everything::{Item, Reply};
    use crate::gfx::Canvas;
    use crate::view::View;

    fn page(rows: Range<u32>) -> Reply {
        let item = |i| Item { name: format!("one {i}.txt"), ..Item::default() };
        Reply { total: 100, offset: rows.start, items: rows.map(item).collect() }
    }

    fn long_list() -> View {
        let mut v = View::new();
        v.edit.set("one");
        let mut next = v.search();
        while let Some(request) = next {
            next = v.receive(request.id, page(0..60));
        }
        v
    }

    #[test]
    fn the_row_under_a_resting_mouse_changes_with_the_wheel() {
        let mut v = long_list();
        let canvas = Canvas::new(830, 864, 96.0).unwrap();
        canvas.frame(v.theme.base, |p| v.paint(p));
        let mouse = (400.0, 400.0);
        v.point_at(v.hit(mouse.0, mouse.1));
        let before = v.hover;
        v.wheel(1.0, 3, mouse);
        while v.glide(true) {
            canvas.frame(v.theme.base, |p| v.paint(p));
            v.follow();
            v.mouse_at(mouse);
        }
        canvas.frame(v.theme.base, |p| v.paint(p));
        v.follow();
        assert_eq!(v.hover, v.hit(mouse.0, mouse.1));
        assert_ne!(v.hover, before);
        v.point_at(None);
        assert!(!v.follow() && v.hover.is_none());
    }

    #[test]
    fn a_notch_is_never_longer_than_the_list() {
        let mut v = long_list();
        v.wheel(1.0, 3, (0.0, 0.0));
        assert_eq!(v.goal, 96.0);
        v.wheel(1.0, u32::MAX, (0.0, 0.0));
        assert_eq!(v.goal, 96.0 + v.list().h);
    }

    #[test]
    fn the_thumb_follows_the_mouse() {
        let mut v = long_list();
        let (list, top) = (v.list(), v.thumb().unwrap());
        v.grab(top.y + 5.0);
        assert_eq!(v.scroll, 0.0);
        v.drag_to(top.y + 105.0);
        assert!((v.thumb().unwrap().y - top.y - 100.0).abs() < 0.1);
        v.drag_to(list.bottom() + 500.0);
        assert_eq!(v.scroll, v.max_scroll());
        v.drag_to(top.y + 5.0);
        assert_eq!(v.scroll, 0.0);
        v.release();
        let middle = list.y + list.h / 2.0;
        v.grab(middle);
        let thumb = v.thumb().unwrap();
        assert!((thumb.y + thumb.h / 2.0 - middle).abs() < 0.1);
    }

    #[test]
    fn a_new_page_does_not_move_the_list_under_a_dragged_thumb() {
        let mut v = long_list();
        v.grab(v.list().y + 5.0);
        v.drag_to(v.list().bottom() - 80.0);
        let (before, next) = (v.scroll, v.more().unwrap());
        assert!(before > 0.0);
        v.receive(next.id, page(60..100));
        v.drag_to(v.list().bottom() - 80.0);
        assert_eq!(v.scroll, before);
    }
}
