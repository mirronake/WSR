use std::cell::Cell;

use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::Result;

use super::handle::{WM_EXIT, WM_LAUNCHED, post, tell, window};
use super::{LAUNCHING, backdrop, hide, repaint, search, view};
use crate::com::Com;
use crate::everything::{self, Item, Trouble};
use crate::launch::{self, How};
use crate::query::Filter;
use crate::view::{Pick, Target};
use crate::{clipboard, crash, setup, update};

pub fn run(target: Target) {
    match target {
        Target::Field | Target::Scrollbar | Target::MenuBack => {}
        Target::Clear => {
            view(|v| v.edit.set(""));
            search();
        }
        Target::Chip(filter) => {
            view(|v| v.filter = filter);
            search();
        }
        Target::MoreApps => run(Target::Chip(Filter::Apps)),
        Target::Order | Target::Settings => {
            view(|v| v.open_menu(target));
            repaint();
        }
        Target::Toggle(setting) => setting.toggle(),
        Target::CheckUpdate => {
            hide();
            update::check();
        }
        Target::Report => {
            hide();
            crash::report();
        }
        Target::Quit => post(WM_EXIT),
        Target::SetOrder(order) => {
            view(|v| v.order = order);
            search();
        }
        Target::Menu(item) => choose(Some(item)),
        Target::Row(i) => {
            view(|v| v.select(i));
            if view(|v| v.pick().is_some()) {
                open(How::Open);
            }
        }
        Target::Open(how) => open(how),
        Target::Folder => {
            if let Some(file) = picked_file() {
                launching(move || launch::show_in_folder(&file.path()));
            }
        }
        Target::CopyPath => copy(Item::path),
        Target::CopyName => copy(|file| file.name.clone()),
        Target::Everything => {
            let text = view(|v| v.everything_search());
            match everything::exe() {
                Some(exe) => launching(move || everything::open(&exe, &text)),
                None => {
                    hide();
                    setup::offer_everything();
                }
            }
        }
        Target::Fix => match view(|v| v.trouble) {
            Some(Trouble::NotRunning) => match everything::exe() {
                Some(exe) => drop(everything::start(&exe)),
                None => run(Target::Everything),
            },
            Some(_) => search(),
            None => run(Target::Chip(Filter::All)),
        },
    }
}

pub fn choose(item: Option<usize>) {
    let act = view(|v| v.choose(item));
    repaint();
    if let Some(act) = act {
        run(act);
    }
}

pub fn open(how: How) {
    let Some(pick) = view(|v| v.pick()) else {
        view(|v| v.open_later(how));
        return;
    };
    if !pick.allows(how) {
        return;
    }
    let id = pick.id();
    if let Pick::App(app) = &pick
        && !app.is_setting()
    {
        view(|v| v.launches.add(&id));
    }
    launching(move || launch::open(&id, how));
}

fn picked_file() -> Option<Item> {
    match view(|v| v.pick())? {
        Pick::File(file) => Some(file),
        Pick::App(_) => None,
    }
}

fn copy(what: impl Fn(&Item) -> String) {
    if let Some(file) = picked_file()
        && clipboard::copy(&what(&file))
    {
        hide();
    }
}

fn launching(job: impl FnOnce() -> Result<()> + Send + 'static) {
    thread_local! { static NUMBER: Cell<u32> = const { Cell::new(0) }; }
    let number = NUMBER.get().wrapping_add(1);
    NUMBER.set(number);
    LAUNCHING.set(Some(number));
    backdrop::cloak(window(), true);
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    std::thread::spawn(move || {
        let _com = Com::new();
        if let Err(err) = job() {
            probe!("launch: {err}");
        }
        tell(window(), WM_LAUNCHED, number as usize, 0);
    });
}
