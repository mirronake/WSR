use std::collections::HashSet;

use crate::apps::App;
use crate::edit::Edit;
use crate::everything::{Item, Sort, Trouble};
use crate::format;
use crate::gfx::{self, Rect, Style, measure};
use crate::icons::Icons;
use crate::lang::t;
use crate::launch::{How, Launches};
use crate::menu::{self, Menu};
use crate::query::Filter;
use crate::settings::Setting;
use crate::theme::Theme;
use crate::window;

mod paint;
mod scroll;
mod search;

const PAD: f32 = 16.0;
const FIELD: f32 = 40.0;
const CHIP: f32 = 32.0;
const CHIPS_TOP: f32 = PAD + FIELD + 12.0;
const LIST_TOP: f32 = CHIPS_TOP + CHIP + 8.0;
const FOOTER: f32 = 52.0;
const ROW: f32 = 48.0;
const HEADER: f32 = 34.0;
const APPS_IN_ALL: usize = 4;

mod glyph {
    pub const SEARCH: &str = "\u{E721}";
    pub const CLEAR: &str = "\u{E711}";
    pub const DOWN: &str = "\u{E70D}";
    pub const UP: &str = "\u{E70E}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const GEAR: &str = "\u{E713}";
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Order {
    #[default]
    Best,
    Date,
    Name,
    Size,
}

impl Order {
    pub const ALL: [Order; 4] = [Self::Best, Self::Date, Self::Name, Self::Size];

    pub fn title(self) -> &'static str {
        match self {
            Self::Best => t("Релевантность", "Relevance"),
            Self::Date => t("Дата изменения", "Date modified"),
            Self::Name => t("Имя", "Name"),
            Self::Size => t("Размер", "Size"),
        }
    }

    fn sort(self) -> Sort {
        match self {
            Self::Best | Self::Date => Sort::ModifiedDesc,
            Self::Name => Sort::Name,
            Self::Size => Sort::SizeDesc,
        }
    }
}

pub fn prompt() -> &'static str {
    t("Поиск приложений, файлов и параметров", "Search for apps, files and settings")
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Field,
    Clear,
    Chip(Filter),
    Order,
    Row(usize),
    MoreApps,
    Open(How),
    Folder,
    CopyPath,
    CopyName,
    SetOrder(Order),
    Menu(usize),
    MenuBack,
    Everything,
    Settings,
    Toggle(Setting),
    CheckUpdate,
    Report,
    Quit,
    Fix,
    Scrollbar,
}

enum Row {
    Header { title: String, note: String, more: bool },
    App(usize),
    File(usize),
}

#[derive(Clone, Debug)]
pub enum Pick {
    App(App),
    File(Item),
}

impl Pick {
    pub fn id(&self) -> String {
        match self {
            Self::App(app) => app.id.clone(),
            Self::File(item) => item.path(),
        }
    }

    pub fn allows(&self, how: How) -> bool {
        match (how, self) {
            (How::Open, _) => true,
            (How::Admin, Self::App(app)) => !app.is_setting(),
            (How::Admin, Self::File(item)) => {
                let name = item.name.to_lowercase();
                !item.folder && [".exe", ".bat", ".cmd", ".lnk"].iter().any(|e| name.ends_with(e))
            }
            (How::Properties, pick) => matches!(pick, Self::File(_)),
        }
    }
}

struct Notice {
    icon: &'static str,
    title: &'static str,
    note: &'static str,
    button: Option<&'static str>,
}

#[derive(Default)]
pub struct View {
    pub edit: Edit,
    pub filter: Filter,
    pub order: Order,
    pub theme: Theme,
    pub icons: Icons,
    pub launches: Launches,
    pub size: (f32, f32),
    pub scale: f32,
    pub caret_on: bool,
    pub hover: Option<Target>,
    apps: Vec<App>,
    found: Vec<usize>,
    files: Vec<Item>,
    known: HashSet<u64>,
    total: u32,
    received: u32,
    pub waiting: bool,
    stale: bool,
    later: Option<How>,
    pending: Vec<Item>,
    swapped: Option<String>,
    words: Vec<String>,
    pub trouble: Option<Trouble>,
    not_installed: bool,
    generation: u32,
    rows: Vec<Row>,
    tops: Vec<f32>,
    selected: usize,
    scroll: f32,
    goal: f32,
    rolled: Option<(f32, f32)>,
    drag: Option<scroll::Drag>,
    regions: Vec<(Rect, Target)>,
    menu: Option<Menu>,
    shift: f32,
}

impl View {
    pub fn new() -> Self {
        Self { launches: Launches::read(), size: window::SIZE, scale: 1.0, ..Self::default() }
    }

    pub fn forget(&mut self) {
        let old = std::mem::take(self);
        *self = Self {
            theme: old.theme,
            icons: old.icons,
            launches: old.launches,
            size: old.size,
            scale: old.scale,
            apps: old.apps,
            generation: old.generation + 1,
            ..Self::default()
        };
        self.icons.forget();
    }

    pub fn set_apps(&mut self, apps: Vec<App>) {
        self.menu = None;
        self.apps = apps;
        self.find_apps();
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.rows.clear();
        let empty = self.edit.text.trim().is_empty();
        if matches!(self.filter, Filter::All | Filter::Apps) && !self.found.is_empty() {
            let shown = if self.filter == Filter::All && !empty { APPS_IN_ALL } else { usize::MAX };
            let title = match (empty, self.filter) {
                (true, Filter::All) => t("Часто используемые", "Frequently used"),
                (true, _) => t("Приложения", "Apps"),
                _ => t("Приложения и параметры", "Apps and settings"),
            };
            let more = self.found.len() > shown;
            let note = if more {
                format!("{} ({})", t("Показать все", "Show all"), format::number(self.found.len() as u32))
            } else {
                String::new()
            };
            self.rows.push(Row::Header { title: title.into(), note, more });
            self.rows.extend(self.found.iter().take(shown).map(|&i| Row::App(i)));
        }
        if !self.files.is_empty() {
            let title = match (empty, self.filter) {
                (true, _) if matches!(self.order, Order::Best | Order::Date) => {
                    t("Недавно изменённые", "Recently modified")
                }
                (true, _) => t("Файлы", "Files"),
                (_, Filter::All) => t("Файлы и папки", "Files and folders"),
                (_, Filter::Apps) => t("Исполняемые файлы", "Executable files"),
                (_, filter) => filter.title(),
            };
            let title = match &self.swapped {
                Some(other) => format!("{title} {} «{other}»", t("по запросу", "for")),
                None => title.to_owned(),
            };
            let note = if empty { String::new() } else { format::number(self.total) };
            self.rows.push(Row::Header { title, note, more: false });
            self.rows.extend((0..self.files.len()).map(Row::File));
        }
        let mut y = 0.0;
        self.tops.clear();
        for row in &self.rows {
            self.tops.push(y);
            y += if matches!(row, Row::Header { .. }) { HEADER } else { ROW };
        }
        self.tops.push(y);
        if !self.selectable(self.selected) {
            self.selected = self.first();
        }
        self.keep_scroll();
    }

    fn selectable(&self, i: usize) -> bool {
        matches!(self.rows.get(i), Some(Row::App(_) | Row::File(_)))
    }

    pub fn select(&mut self, i: usize) {
        if self.selectable(i) {
            self.selected = i;
        }
    }

    pub fn pick(&self) -> Option<Pick> {
        self.shown().filter(|pick| !self.stale || matches!(pick, Pick::App(_)))
    }

    fn shown(&self) -> Option<Pick> {
        match self.rows.get(self.selected)? {
            Row::App(i) => self.apps.get(*i).cloned().map(Pick::App),
            Row::File(i) => self.files.get(*i).cloned().map(Pick::File),
            Row::Header { .. } => None,
        }
    }

    fn first(&self) -> usize {
        (0..self.rows.len()).find(|&i| self.selectable(i)).unwrap_or(0)
    }

    pub fn walk(&mut self, by: i32) {
        let (at, steps) = (self.selected, by.unsigned_abs() as usize);
        let rows = |i: &usize| self.selectable(*i);
        let to = if by < 0 {
            (0..at).rev().filter(rows).take(steps).last()
        } else {
            (at + 1..self.rows.len()).filter(rows).take(steps).last()
        };
        self.selected = to.unwrap_or(at);
        self.reveal();
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Target> {
        let of_menu = |t: &Target| matches!(t, Target::Menu(_) | Target::MenuBack);
        self.regions
            .iter()
            .rev()
            .find(|(r, t)| r.contains(x, y) && of_menu(t) == self.menu.is_some())
            .map(|(_, target)| *target)
    }

    pub fn point_at(&mut self, target: Option<Target>) -> bool {
        self.rolled = None;
        if self.hover == target {
            return false;
        }
        self.hover = target;
        if let Some(menu) = &mut self.menu {
            menu.lit = if let Some(Target::Menu(i)) = target { Some(i) } else { None };
        }
        true
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn close_menu(&mut self) {
        self.menu = None;
        self.hover = None;
    }

    pub fn open_menu(&mut self, of: Target) {
        let Some(&(button, _)) = self.regions.iter().find(|(_, target)| *target == of) else { return };
        let items = if of == Target::Order { menu::orders(self.order) } else { menu::settings() };
        self.menu = Some(Menu::by(of, button, items, self.size));
        self.hover = None;
    }

    pub fn open_row_menu(&mut self, at: Option<(f32, f32)>) {
        let Some(pick) = self.pick() else { return };
        let items = menu::actions(matches!(pick, Pick::File(_)), pick.allows(How::Admin));
        let at = at.unwrap_or_else(|| {
            self.reveal();
            self.scroll = self.goal;
            (PAD + 52.0, LIST_TOP + self.tops[self.selected] - self.scroll + ROW - 6.0)
        });
        self.menu = Some(Menu::at(Target::Row(self.selected), at, items, self.size));
        self.hover = None;
    }

    pub fn menu_walk(&mut self, by: i32) {
        if let Some(menu) = &mut self.menu {
            menu.walk(by);
        }
    }

    pub fn choose(&mut self, item: Option<usize>) -> Option<Target> {
        self.hover = None;
        let menu = self.menu.take()?;
        menu.act(item.or(menu.lit)?)
    }

    fn field_text(&self) -> Rect {
        let clear = if self.edit.text.is_empty() { 16.0 } else { 44.0 };
        Rect::new(PAD + 44.0, PAD, self.size.0 - PAD * 2.0 - 44.0 - clear, FIELD)
    }

    pub fn caret_at(&self, x: f32) -> usize {
        gfx::caret_at(&self.edit.text, Style::Input, x - self.field_text().x + self.shift)
    }

    fn notice(&self) -> Notice {
        match self.trouble {
            Some(Trouble::NotRunning) => {
                let (title, button) = if self.not_installed {
                    (
                        t("Программа Everything не установлена", "Everything is not installed"),
                        t("Установить Everything", "Install Everything"),
                    )
                } else {
                    (
                        t("Программа Everything не запущена", "Everything is not running"),
                        t("Запустить Everything", "Start Everything"),
                    )
                };
                Notice {
                    icon: glyph::WARNING,
                    title,
                    note: t(
                        "Без неё доступен только поиск приложений и параметров.",
                        "Without it, only apps and settings can be searched.",
                    ),
                    button: Some(button),
                }
            }
            Some(Trouble::Loading) => Notice {
                icon: glyph::SEARCH,
                title: t("Выполняется индексирование файлов", "Indexing files"),
                note: t(
                    "Обычно это занимает несколько секунд. Результаты отобразятся автоматически.",
                    "This usually takes a few seconds. Results will appear automatically.",
                ),
                button: None,
            },
            Some(Trouble::Lite) => Notice {
                icon: glyph::WARNING,
                title: t("Эта версия Everything не поддерживается", "This version of Everything is not supported"),
                note: t(
                    "Everything Lite не принимает запросы. Установите полную версию.",
                    "Everything Lite does not accept queries. Install the full version.",
                ),
                button: Some(t("Повторить", "Try again")),
            },
            Some(Trouble::Silent) => Notice {
                icon: glyph::WARNING,
                title: t("Программа Everything не отвечает", "Everything is not responding"),
                note: t("Повторите попытку или перезапустите программу.", "Try again or restart the program."),
                button: Some(t("Повторить", "Try again")),
            },
            None if self.filter == Filter::All => Notice {
                icon: glyph::SEARCH,
                title: t("Результаты не найдены", "No results found"),
                note: t(
                    "Проверьте правильность запроса или сократите его.",
                    "Check the spelling or shorten the query.",
                ),
                button: None,
            },
            None => Notice {
                icon: glyph::SEARCH,
                title: t("Результаты не найдены", "No results found"),
                note: t("В выбранной категории совпадений нет.", "There are no matches in the selected category."),
                button: Some(t("Искать во всех категориях", "Search all categories")),
            },
        }
    }

    pub fn spoken(&self) -> String {
        if let Some(menu) = &self.menu {
            return menu.spoken();
        }
        match self.shown() {
            Some(Pick::App(app)) => format!("{}, {}", app.name, app.kind()),
            Some(Pick::File(item)) if item.folder => {
                format!("{}, {}, {}", item.name, t("папка", "folder"), item.parent)
            }
            Some(Pick::File(item)) => format!("{}, {}", item.name, item.parent),
            None if self.waiting => String::new(),
            None => {
                let Notice { title, note, .. } = self.notice();
                format!("{title}. {note}")
            }
        }
    }

    pub fn caret_place(&self) -> (f32, f32) {
        let area = self.field_text();
        (area.x + measure(&self.edit.text[..self.edit.caret], Style::Input) - self.shift, area.y + 9.0)
    }
}
