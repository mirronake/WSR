use std::ops::Range;

use super::{CHIP, CHIPS_TOP, FIELD, FOOTER, Notice, PAD, Row, Target, View, glyph, prompt};
use crate::apps::App;
use crate::everything::Item;
use crate::format;
use crate::gfx::{Align, Painter, Rect, Style, measure};
use crate::icons::{Icons, Want, want};
use crate::lang::t;
use crate::menu::{self, Choice};
use crate::query::{self, Filter};

const ICON: f32 = 32.0;

impl View {
    pub fn paint(&mut self, p: &Painter) {
        self.regions.clear();
        let (th, list) = (self.theme, self.list());
        p.fill(list, 0.0, th.body);
        p.fill(Rect::new(0.0, list.y - 1.0, list.w, 1.0), 0.0, th.seam);
        p.fill(Rect::new(0.0, list.bottom(), list.w, 1.0), 0.0, th.seam);
        self.paint_field(p);
        self.paint_chips(p);
        self.paint_list(p);
        self.paint_footer(p);
        if let Some(menu) = &self.menu {
            menu.paint(p, &self.theme, &mut self.regions);
        }
    }

    fn paint_field(&mut self, p: &Painter) {
        let th = self.theme;
        let field = Rect::new(PAD, PAD, self.size.0 - PAD * 2.0, FIELD);
        p.fill(field, FIELD / 2.0, th.field);
        p.edge(field, FIELD / 2.0, th.field_edge);
        self.regions.push((field, Target::Field));
        p.text(glyph::SEARCH, Style::Icon, Rect::new(field.x + 8.0, field.y, 32.0, FIELD), th.accent, Align::Center);
        let area = self.field_text();
        let caret = measure(&self.edit.text[..self.edit.caret], Style::Input);
        self.shift = self.shift.min(caret).max(caret - area.w + 2.0).max(0.0);
        p.clip(area, || {
            if self.edit.text.is_empty() {
                p.text(prompt(), Style::Input, area, th.muted, Align::Left);
            }
            let selection = self.edit.selection();
            if !selection.is_empty() {
                let start = measure(&self.edit.text[..selection.start], Style::Input);
                let end = measure(&self.edit.text[..selection.end], Style::Input);
                let place = Rect::new(area.x + start - self.shift, area.y + 9.0, end - start, FIELD - 18.0);
                let [r, g, b, _] = th.accent;
                p.fill(place, 2.0, [r, g, b, 0.35]);
            }
            p.text(
                &self.edit.text,
                Style::Input,
                Rect::new(area.x - self.shift, area.y, 1e5, FIELD),
                th.text,
                Align::Left,
            );
            if self.caret_on {
                p.fill(
                    Rect::new((area.x + caret - self.shift).round(), area.y + 11.0, 1.0, FIELD - 22.0),
                    0.0,
                    th.text,
                );
            }
        });
        if !self.edit.text.is_empty() {
            let clear = Rect::new(field.right() - 36.0, field.y + 6.0, 28.0, 28.0);
            self.button(p, clear, 14.0, Target::Clear, false);
            p.text(glyph::CLEAR, Style::IconSmall, clear, th.muted, Align::Center);
        }
    }

    fn button(&mut self, p: &Painter, r: Rect, radius: f32, target: Target, filled: bool) {
        if filled {
            p.fill(r, radius, self.theme.chip);
        }
        if self.hover == Some(target) {
            p.fill(r, radius, self.theme.selected);
        }
        self.regions.push((r, target));
    }

    fn paint_chips(&mut self, p: &Painter) {
        let th = self.theme;
        let mut x = PAD;
        for filter in Filter::ALL {
            let on = filter == self.filter;
            let title = filter.title();
            let chip = Rect::new(x, CHIPS_TOP, (measure(title, Style::Strong) + 22.0).ceil(), CHIP);
            if on {
                p.fill(chip, CHIP / 2.0, th.accent);
                self.regions.push((chip, Target::Chip(filter)));
            } else {
                self.button(p, chip, CHIP / 2.0, Target::Chip(filter), true);
            }
            p.text(title, Style::Strong, chip, if on { th.on_accent } else { th.text }, Align::Center);
            x = chip.right() + 6.0;
        }
        if self.files.is_empty() && !self.waiting {
            return;
        }
        let title = self.order.title();
        let right = self.size.0 - PAD;
        let full = (measure(title, Style::Caption) + 40.0).ceil();
        let room = right - x - 4.0;
        let w = if full <= room { full } else { 36.0 };
        let order = Rect::new(right - w, CHIPS_TOP, w, CHIP);
        let open = self.menu.as_ref().is_some_and(|m| m.of == Target::Order);
        self.button(p, order, 6.0, Target::Order, open);
        if full <= room {
            p.text(title, Style::Caption, Rect::new(order.x + 12.0, order.y, w - 36.0, CHIP), th.muted, Align::Left);
        }
        p.text(
            if open { glyph::UP } else { glyph::DOWN },
            Style::IconSmall,
            Rect::new(order.right() - 28.0, order.y, 20.0, CHIP),
            th.muted,
            Align::Center,
        );
    }

    fn paint_list(&mut self, p: &Painter) {
        let list = self.list();
        if self.rows.is_empty() {
            return self.paint_empty(p, list);
        }
        let mut icons = std::mem::take(&mut self.icons);
        let mut regions = Vec::new();
        let first = self.tops[1..].partition_point(|&bottom| bottom < self.scroll);
        p.clip(list, || {
            for (i, row) in self.rows.iter().enumerate().skip(first) {
                let r = Rect::new(
                    PAD - 4.0,
                    list.y + self.tops[i] - self.scroll,
                    list.w - PAD * 2.0 + 8.0,
                    self.tops[i + 1] - self.tops[i],
                );
                if r.y > list.bottom() {
                    break;
                }
                if self.selectable(i) {
                    regions.push((r, Target::Row(i)));
                    self.paint_plate(p, r, i);
                }
                match row {
                    Row::Header { title, note, more } => self.paint_header(p, r, title, note, *more, &mut regions),
                    Row::App(n) => self.paint_app(p, r, &self.apps[*n], &mut icons),
                    Row::File(n) => self.paint_file(p, r, &self.files[*n], &mut icons),
                }
            }
        });
        self.icons = icons;
        self.regions.extend(regions.into_iter().map(|(r, target): (Rect, Target)| {
            let top = r.y.max(list.y);
            (Rect::new(r.x, top, r.w, r.bottom().min(list.bottom()) - top), target)
        }));
        if self.trouble.is_some() {
            let top = list.y + self.content() - self.scroll;
            let room = list.bottom() - top;
            if room > 60.0 {
                self.paint_empty(p, Rect::new(list.x, top, list.w, room));
            }
        }
        if let Some(thumb) = self.thumb() {
            let wide = self.hover == Some(Target::Scrollbar) || self.drag.is_some();
            let w = if wide { 6.0 } else { 3.0 };
            let [r, g, b, _] = self.theme.text;
            p.fill(
                Rect::new(thumb.right() - w - 2.0, thumb.y + 2.0, w, thumb.h - 4.0),
                w / 2.0,
                [r, g, b, if wide { 0.5 } else { 0.32 }],
            );
            self.regions.push((Rect::new(thumb.x, list.y, thumb.w, list.h), Target::Scrollbar));
        }
    }

    fn paint_plate(&self, p: &Painter, r: Rect, i: usize) {
        let plate = Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0);
        if i == self.selected {
            p.fill(plate, 6.0, self.theme.selected);
            p.fill(Rect::new(plate.x, plate.y + (plate.h - 18.0) / 2.0, 3.0, 18.0), 1.5, self.theme.accent);
        } else if self.hover == Some(Target::Row(i)) {
            p.fill(plate, 6.0, self.theme.hover);
        }
    }

    fn paint_header(
        &self,
        p: &Painter,
        r: Rect,
        title: &str,
        note: &str,
        more: bool,
        regions: &mut Vec<(Rect, Target)>,
    ) {
        let line = Rect::new(r.x + 12.0, r.y + 4.0, r.w - 24.0, r.h - 6.0);
        let w = measure(title, Style::Strong).ceil().min(line.w - 80.0);
        p.text(title, Style::Strong, Rect::new(line.x, line.y, w + 1.0, line.h), self.theme.text, Align::Left);
        if more {
            let nw = measure(note, Style::Caption).ceil() + 20.0;
            let link = Rect::new(line.right() - nw + 10.0, line.y + 1.0, nw, line.h - 2.0);
            if self.hover == Some(Target::MoreApps) {
                p.fill(link, 6.0, self.theme.selected);
            }
            p.text(note, Style::Caption, link, self.theme.accent, Align::Center);
            regions.push((link, Target::MoreApps));
        } else {
            p.text(
                note,
                Style::Caption,
                Rect::new(line.x + w + 8.0, line.y + 0.5, 200.0, line.h),
                self.theme.muted,
                Align::Left,
            );
        }
    }

    fn marks(&self, text: &str) -> Vec<Range<usize>> {
        self.words.iter().filter_map(|word| query::find(text, word)).collect()
    }

    fn paint_icon(&self, p: &Painter, r: Rect, want: Want, icons: &mut Icons) {
        let place = Rect::new(r.x + 12.0, r.y + (r.h - ICON) / 2.0, ICON, ICON);
        let size = (ICON * self.scale).round() as i32;
        let drawn = icons.with(want, size, |icon| p.icon(icon, place));
        if drawn.is_none() {
            p.fill(Rect::new(place.x + 4.0, place.y + 4.0, ICON - 8.0, ICON - 8.0), 5.0, self.theme.hover);
        }
    }

    fn paint_app(&self, p: &Painter, r: Rect, app: &App, icons: &mut Icons) {
        let th = self.theme;
        let key = if app.is_setting() { "shell:settings".into() } else { app.id.clone() };
        self.paint_icon(p, r, Want { key, source: app.id.clone(), thumbnail: false }, icons);
        let x = r.x + 12.0 + ICON + 12.0;
        p.marked(
            &app.name,
            Style::Name,
            Rect::new(x, r.y, r.right() - 130.0 - x, r.h),
            th.text,
            (&self.marks(&app.name), th.accent),
        );
        p.text(app.kind(), Style::Caption, Rect::new(r.right() - 122.0, r.y, 110.0, r.h), th.muted, Align::Right);
    }

    fn paint_file(&self, p: &Painter, r: Rect, item: &Item, icons: &mut Icons) {
        let th = self.theme;
        self.paint_icon(p, r, want(item), icons);
        let x = r.x + 12.0 + ICON + 12.0;
        let size = Rect::new(r.right() - 12.0 - 76.0, r.y, 76.0, r.h);
        let date = Rect::new(size.x - 112.0, r.y, 104.0, r.h);
        let w = date.x - 12.0 - x;
        p.marked(
            &item.name,
            Style::Name,
            Rect::new(x, r.y + 5.0, w, 20.0),
            th.text,
            (&self.marks(&item.name), th.accent),
        );
        let place = if item.parent.is_empty() { t("Диск", "Drive") } else { &item.parent };
        p.text(place, Style::Path, Rect::new(x, r.y + 25.0, w, 17.0), th.muted, Align::Left);
        p.text(&format::when(item.modified), Style::Caption, date, th.muted, Align::Right);
        let bytes = item.size.map(format::bytes).unwrap_or_default();
        p.text(&bytes, Style::Caption, size, th.muted, Align::Right);
    }

    fn paint_empty(&mut self, p: &Painter, r: Rect) {
        if self.waiting {
            return;
        }
        let th = self.theme;
        let Notice { icon, title, note, button } = self.notice();
        let mid = r.y + (r.h * 0.42).max(56.0);
        if r.h > 260.0 {
            p.text(icon, Style::IconBig, Rect::new(r.x, mid - 92.0, r.w, 56.0), th.muted, Align::Center);
        }
        p.text(title, Style::Title, Rect::new(r.x, mid - 24.0, r.w, 28.0), th.text, Align::Center);
        p.text(note, Style::Name, Rect::new(r.x, mid + 8.0, r.w, 22.0), th.muted, Align::Center);
        if let Some(text) = button {
            let w = (measure(text, Style::Strong) + 36.0).ceil();
            let place = Rect::new(r.x + (r.w - w) / 2.0, mid + 46.0, w, 34.0);
            p.fill(place, 6.0, th.accent);
            if self.hover == Some(Target::Fix) {
                p.fill(place, 6.0, th.hover);
            }
            p.text(text, Style::Strong, place, th.on_accent, Align::Center);
            self.regions.push((place, Target::Fix));
        }
    }

    fn paint_footer(&mut self, p: &Painter) {
        let th = self.theme;
        let bar = Rect::new(0.0, self.size.1 - FOOTER, self.size.0, FOOTER);
        let line = Rect::new(PAD - 4.0, bar.y + 10.0, bar.w, 32.0);
        let text = t("Открыть в Everything", "Open in Everything");
        let w = (measure(text, Style::Strong) + 48.0).ceil();
        let everything = Rect::new(bar.w - PAD - w, line.y, w, line.h);
        self.button(p, everything, 6.0, Target::Everything, true);
        p.text(
            glyph::OPEN,
            Style::IconSmall,
            Rect::new(everything.x + 12.0, line.y, 16.0, line.h),
            th.accent,
            Align::Center,
        );
        p.text(text, Style::Strong, Rect::new(everything.x + 36.0, line.y, w - 44.0, line.h), th.text, Align::Left);
        let gear = Rect::new(everything.x - 6.0 - line.h, line.y, line.h, line.h);
        let open = self.menu.as_ref().is_some_and(|m| m.of == Target::Settings);
        self.button(p, gear, 6.0, Target::Settings, open);
        p.text(glyph::GEAR, Style::IconMenu, gear, th.muted, Align::Center);
        let hints = match self.rows.get(self.selected) {
            Some(Row::App(i)) => menu::actions(false, !self.apps[*i].is_setting()),
            Some(Row::File(_)) => menu::actions(true, false),
            _ => Vec::new(),
        };
        let mut x = line.x;
        for Choice { act, key, text, .. } in hints.into_iter().take(3) {
            let (kw, lw) = ((measure(key, Style::Caption) + 12.0).ceil(), measure(text, Style::Caption).ceil() + 1.0);
            let whole = Rect::new(x, line.y, kw + lw + 24.0, line.h);
            if whole.right() > gear.x - 4.0 {
                break;
            }
            self.button(p, whole, 6.0, act, false);
            let cap = Rect::new(x + 8.0, line.y + 6.0, kw, 20.0);
            p.fill(cap, 4.0, th.chip);
            p.edge(cap, 4.0, th.field_edge);
            p.text(key, Style::Caption, cap, th.muted, Align::Center);
            p.text(text, Style::Caption, Rect::new(cap.right() + 8.0, line.y, lw, line.h), th.text, Align::Left);
            x = whole.right() + 2.0;
        }
    }
}
