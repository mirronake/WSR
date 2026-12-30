use crate::gfx::{Align, Painter, Rect, Style, measure};
use crate::lang::t;
use crate::launch::How;
use crate::settings::Setting;
use crate::theme::Theme;
use crate::view::{Order, Target};
use crate::{crash, update};

const ITEM: f32 = 36.0;
const LINE: f32 = 9.0;
const INSIDE: f32 = 4.0;
const EDGE: f32 = 8.0;
const RADIUS: f32 = 8.0;

const CHECK: &str = "\u{E73E}";

pub struct Choice {
    pub act: Target,
    icon: &'static str,
    pub text: &'static str,
    pub key: &'static str,
    on: bool,
    line: bool,
}

impl Choice {
    const fn new(act: Target, icon: &'static str, text: &'static str, key: &'static str) -> Self {
        Self { act, icon, text, key, on: false, line: false }
    }

    const fn after_line(self) -> Self {
        Self { line: true, ..self }
    }
}

pub fn orders(now: Order) -> Vec<Choice> {
    let icon = |order| match order {
        Order::Best => "\u{E734}",
        Order::Date => "\u{E823}",
        Order::Name => "\u{E8D2}",
        Order::Size => "\u{EDA2}",
    };
    Order::ALL
        .iter()
        .map(|&o| Choice { on: o == now, ..Choice::new(Target::SetOrder(o), icon(o), o.title(), "") })
        .collect()
}

pub fn settings() -> Vec<Choice> {
    let mut all: Vec<_> = Setting::all()
        .map(|s| Choice::new(Target::Toggle(s), if s.on() { CHECK } else { "" }, s.title(), ""))
        .collect();
    let mut quit = Choice::new(Target::Quit, "\u{E7E8}", t("Завершить работу WSR", "Exit WSR"), "").after_line();
    if update::repository().is_some() {
        all.push(Choice::new(Target::CheckUpdate, "\u{E895}", update::title(), "").after_line());
        all.push(Choice::new(Target::Report, "\u{ED15}", crash::title(), ""));
        quit.line = false;
    }
    all.push(quit);
    all
}

pub fn actions(file: bool, admin: bool) -> Vec<Choice> {
    let mut all = vec![Choice::new(Target::Open(How::Open), "\u{E8A7}", t("Открыть", "Open"), "Enter")];
    if admin {
        all.push(Choice::new(
            Target::Open(How::Admin),
            "\u{E7EF}",
            t("Запуск от имени администратора", "Run as administrator"),
            "Ctrl+Shift+Enter",
        ));
    }
    if file {
        all.extend([
            Choice::new(Target::Folder, "\u{E838}", t("Показать в проводнике", "Show in File Explorer"), "Ctrl+Enter"),
            Choice::new(Target::CopyPath, "\u{E8C8}", t("Копировать путь", "Copy path"), "Ctrl+C").after_line(),
            Choice::new(Target::CopyName, "\u{E8AC}", t("Копировать имя", "Copy name"), ""),
            Choice::new(Target::Open(How::Properties), "\u{E946}", t("Свойства", "Properties"), "Alt+Enter")
                .after_line(),
        ]);
    }
    all
}

pub struct Menu {
    pub of: Target,
    items: Vec<Choice>,
    place: Rect,
    pub lit: Option<usize>,
}

impl Menu {
    pub fn by(of: Target, button: Rect, items: Vec<Choice>, window: (f32, f32)) -> Self {
        let (w, h) = size(&items);
        let under = button.bottom() + 4.0;
        let y = if under + h > window.1 - EDGE { button.y - 4.0 - h } else { under };
        Self::put(of, (button.right() - w, y), (w, h), items, window)
    }

    pub fn at(of: Target, (x, y): (f32, f32), items: Vec<Choice>, window: (f32, f32)) -> Self {
        let (w, h) = size(&items);
        let flip = |at: f32, size: f32, all: f32| if at + size > all - EDGE { at - size } else { at };
        Self::put(of, (flip(x, w, window.0), flip(y, h, window.1)), (w, h), items, window)
    }

    fn put(of: Target, (x, y): (f32, f32), (w, h): (f32, f32), items: Vec<Choice>, window: (f32, f32)) -> Self {
        let fit = |at: f32, size: f32, all: f32| at.min(all - EDGE - size).max(EDGE).round();
        Self { of, items, place: Rect::new(fit(x, w, window.0), fit(y, h, window.1), w, h), lit: None }
    }

    pub fn walk(&mut self, by: i32) {
        let n = self.items.len() as i32;
        let from = self.lit.map_or(if by > 0 { -1 } else { n }, |i| i as i32);
        self.lit = Some((from + by).rem_euclid(n) as usize);
    }

    pub fn spoken(&self) -> String {
        let Some(item) = self.lit.and_then(|i| self.items.get(i)) else { return String::new() };
        let on = item.on || item.icon == CHECK;
        if on { format!("{}, {}", item.text, t("включено", "on")) } else { item.text.to_owned() }
    }

    pub fn act(&self, item: usize) -> Option<Target> {
        self.items.get(item).map(|c| c.act)
    }

    pub fn paint(&self, p: &Painter, th: &Theme, regions: &mut Vec<(Rect, Target)>) {
        let r = self.place;
        const LAYERS: u8 = 10;
        for i in 1..=LAYERS {
            let s = f32::from(i);
            p.fill(
                Rect::new(r.x - s, r.y - s + 4.0, r.w + s * 2.0, r.h + s * 2.0),
                RADIUS + s,
                [0.0, 0.0, 0.0, if th.light { 0.010 } else { 0.026 }],
            );
        }
        p.replace(r, RADIUS, th.panel);
        p.edge(r, RADIUS, th.field_edge);
        regions.push((r, Target::MenuBack));
        let mut y = r.y + INSIDE;
        for (i, item) in self.items.iter().enumerate() {
            if item.line {
                p.fill(Rect::new(r.x + 1.0, y + (LINE - 1.0) / 2.0, r.w - 2.0, 1.0), 0.0, th.hairline);
                y += LINE;
            }
            let row = Rect::new(r.x + INSIDE, y, r.w - INSIDE * 2.0, ITEM);
            let plate = Rect::new(row.x, row.y + 1.0, row.w, row.h - 2.0);
            if self.lit == Some(i) {
                p.fill(plate, 5.0, th.selected);
            }
            if item.on {
                p.fill(Rect::new(plate.x, plate.y + (plate.h - 16.0) / 2.0, 3.0, 16.0), 1.5, th.accent);
            }
            p.text(
                item.icon,
                Style::IconMenu,
                Rect::new(row.x + 10.0, row.y, 20.0, row.h),
                if item.on || item.icon == CHECK { th.accent } else { th.muted },
                Align::Center,
            );
            let label = Rect::new(row.x + 40.0, row.y, row.w - 52.0, row.h);
            p.text(item.text, Style::Name, label, th.text, Align::Left);
            p.text(item.key, Style::Caption, label, th.muted, Align::Right);
            regions.push((row, Target::Menu(i)));
            y += ITEM;
        }
    }
}

fn size(items: &[Choice]) -> (f32, f32) {
    let widest = |of: fn(&Choice) -> f32| items.iter().map(of).fold(0.0, f32::max);
    let text = widest(|c| measure(c.text, Style::Name));
    let key = widest(|c| if c.key.is_empty() { 0.0 } else { measure(c.key, Style::Caption) + 28.0 });
    let lines = items.iter().filter(|c| c.line).count() as f32;
    ((INSIDE * 2.0 + 40.0 + text + key + 18.0).ceil(), INSIDE * 2.0 + items.len() as f32 * ITEM + lines * LINE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::SIZE as WINDOW;

    fn inside(menu: &Menu) -> bool {
        let r = menu.place;
        r.x >= EDGE && r.y >= EDGE && r.right() <= WINDOW.0 - EDGE && r.bottom() <= WINDOW.1 - EDGE
    }

    #[test]
    fn stays_inside_the_window() {
        for at in [(0.0, 0.0), (400.0, 300.0), (829.0, 863.0), (829.0, 0.0), (0.0, 863.0)] {
            assert!(inside(&Menu::at(Target::Row(0), at, actions(true, true), WINDOW)), "{at:?}");
        }
        assert!(inside(&Menu::by(Target::Settings, Rect::new(600.0, 822.0, 32.0, 32.0), settings(), WINDOW)));
        assert!(inside(&Menu::by(Target::Order, Rect::new(680.0, 68.0, 134.0, 32.0), orders(Order::Best), WINDOW)));
    }

    #[test]
    fn arrows_go_round() {
        let mut menu = Menu::at(Target::Row(0), (10.0, 10.0), actions(false, true), WINDOW);
        menu.walk(1);
        assert_eq!(menu.lit, Some(0));
        menu.walk(-1);
        assert_eq!(menu.lit.and_then(|i| menu.act(i)), Some(Target::Open(How::Admin)));
        menu.walk(1);
        assert_eq!(menu.lit.and_then(|i| menu.act(i)), Some(Target::Open(How::Open)));
    }
}
