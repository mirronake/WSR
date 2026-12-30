use std::cell::{Cell, OnceCell};
use std::process;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IDCANCEL, SendMessageW, SetForegroundWindow};
use windows::core::{HRESULT, HSTRING, PCWSTR, w};

use crate::com::Com;
use crate::{setup, tray};

const YES: i32 = 100;
const TITLE: PCWSTR = w!("WSR");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Plain,
    Warning,
    Error,
}

pub struct Page {
    title: HSTRING,
    text: HSTRING,
    yes: Option<HSTRING>,
    check: Option<(HSTRING, bool)>,
    look: Look,
}

impl Page {
    pub fn new(title: &str, text: &str) -> Self {
        Self { title: title.into(), text: text.into(), yes: None, check: None, look: Look::Plain }
    }

    pub fn button(self, text: &str) -> Self {
        Self { yes: Some(text.into()), ..self }
    }

    pub fn check(self, text: &str, on: bool) -> Self {
        Self { check: Some((text.into(), on)), ..self }
    }

    pub fn look(self, look: Look) -> Self {
        Self { look, ..self }
    }

    fn with<R>(&self, flow: Option<&Flow>, action: impl FnOnce(&TASKDIALOGCONFIG) -> R) -> R {
        let text = |text: Option<&HSTRING>| text.map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr()));
        let busy = flow.is_some_and(|flow| flow.busy.get());
        let button = TASKDIALOG_BUTTON { nButtonID: YES, pszButtonText: text(self.yes.as_ref()) };
        let mut flags = TDF_ALLOW_DIALOG_CANCELLATION;
        if busy {
            flags |= TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER;
        }
        if self.checked() {
            flags |= TDF_VERIFICATION_FLAG_CHECKED;
        }
        let icon = match self.look {
            Look::Plain => {
                flags |= TDF_USE_HICON_MAIN;
                TASKDIALOGCONFIG_0 { hMainIcon: tray::icon(48) }
            }
            Look::Warning => TASKDIALOGCONFIG_0 { pszMainIcon: TD_WARNING_ICON },
            Look::Error => TASKDIALOGCONFIG_0 { pszMainIcon: TD_ERROR_ICON },
        };
        action(&TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: flags,
            dwCommonButtons: if busy || self.yes.is_some() { TDCBF_CANCEL_BUTTON } else { TDCBF_CLOSE_BUTTON },
            pszWindowTitle: TITLE,
            Anonymous1: icon,
            pszMainInstruction: text(Some(&self.title)),
            pszContent: text(Some(&self.text)),
            cButtons: u32::from(self.yes.is_some()),
            pButtons: &raw const button,
            pszVerificationText: text(self.check.as_ref().map(|(text, _)| text)),
            pfCallback: flow.map(|_| turn as _),
            lpCallbackData: flow.map_or(0, |flow| (&raw const *flow) as isize),
            ..Default::default()
        })
    }

    fn checked(&self) -> bool {
        self.check.as_ref().is_some_and(|(_, on)| *on)
    }

    fn open(&self, flow: Option<&Flow>) -> bool {
        let mut picked = 0;
        let _ = self.with(flow, |config| unsafe { TaskDialogIndirect(config, Some(&mut picked), None, None) });
        picked == YES
    }
}

#[derive(Clone, Default)]
pub struct Token(Arc<AtomicU8>);

impl Token {
    const CANCELLED: u8 = 1;
    const COMMITTED: u8 = 2;

    pub fn commit(&self) -> bool {
        self.settle(Self::COMMITTED)
    }

    fn settle(&self, state: u8) -> bool {
        self.0.compare_exchange(0, state, Ordering::Relaxed, Ordering::Relaxed).is_ok() || self.is(state)
    }

    fn is(&self, state: u8) -> bool {
        self.0.load(Ordering::Relaxed) == state
    }
}

type Job = Box<dyn FnOnce(bool, &Token) -> Page + Send>;

struct Flow {
    wait: Page,
    job: Cell<Option<Job>>,
    work: Cell<Option<JoinHandle<Page>>>,
    last: OnceCell<Page>,
    busy: Cell<bool>,
    checked: Cell<bool>,
    token: Token,
}

impl Flow {
    fn begin(&self) -> bool {
        let Some(job) = self.job.take() else { return false };
        let (checked, token) = (self.checked.get(), self.token.clone());
        self.busy.set(true);
        self.work.set(Some(thread::spawn(move || {
            let _com = Com::new();
            job(checked, &token)
        })));
        true
    }

    fn finish(&self) -> Option<&Page> {
        let work = self.work.take()?;
        if !work.is_finished() {
            self.work.set(Some(work));
            return None;
        }
        self.busy.set(false);
        let page = work.join().ok()?;
        Some(self.last.get_or_init(|| page))
    }
}

pub struct Answer {
    pub yes: bool,
    pub failed: bool,
}

pub fn run(ask: Option<Page>, wait: Page, job: impl FnOnce(bool, &Token) -> Page + Send + 'static) -> Answer {
    let checked = ask.as_ref().is_some_and(Page::checked);
    let failed = |page: &Page| page.look == Look::Error;
    if quiet() {
        let _com = Com::new();
        return Answer { yes: true, failed: failed(&job(checked, &Token::default())) };
    }
    let flow = Flow {
        wait,
        job: Cell::new(Some(Box::new(job))),
        work: Cell::default(),
        last: OnceCell::new(),
        busy: Cell::new(false),
        checked: Cell::new(checked),
        token: Token::default(),
    };
    let yes = match &ask {
        Some(ask) => ask.open(Some(&flow)),
        None => {
            flow.begin();
            flow.wait.open(Some(&flow))
        }
    };
    Answer { yes, failed: flow.last.get().is_some_and(failed) }
}

pub fn show(page: &Page) -> bool {
    quiet() || page.open(None)
}

pub fn fail(title: &str, text: &str) -> ! {
    show(&Page::new(title, text).look(Look::Error));
    process::exit(1)
}

pub fn alone(job: impl FnOnce() + Send + 'static) {
    static BUSY: Mutex<()> = Mutex::new(());
    thread::spawn(move || {
        let Ok(_busy) = BUSY.try_lock() else {
            if let Ok(open) = unsafe { FindWindowW(w!("#32770"), TITLE) } {
                let _ = unsafe { SetForegroundWindow(open) };
            }
            return;
        };
        let _com = Com::new();
        job();
    });
}

fn quiet() -> bool {
    setup::updating() && !crate::has_flag(setup::SHOW) || crate::has_flag("--quiet")
}

unsafe extern "system" fn turn(
    window: HWND,
    message: TASKDIALOG_NOTIFICATIONS,
    wparam: WPARAM,
    _: LPARAM,
    flow: isize,
) -> HRESULT {
    let flow = unsafe { &*(flow as *const Flow) };
    let send = |message: TASKDIALOG_MESSAGES, wparam: i32, lparam: isize| {
        unsafe { SendMessageW(window, message.0 as u32, Some(WPARAM(wparam as usize)), Some(LPARAM(lparam))) };
    };
    let turn_to =
        |page: &Page| page.with(Some(flow), |config| send(TDM_NAVIGATE_PAGE, 0, (&raw const *config) as isize));
    match message {
        TDN_CREATED | TDN_NAVIGATED if flow.busy.get() => send(TDM_SET_PROGRESS_BAR_MARQUEE, 1, 0),
        TDN_VERIFICATION_CLICKED => flow.checked.set(wparam.0 != 0),
        TDN_BUTTON_CLICKED if flow.busy.get() => {
            if !flow.token.settle(Token::CANCELLED) {
                return S_FALSE;
            }
        }
        TDN_BUTTON_CLICKED if wparam.0 == YES as usize => {
            if flow.begin() {
                turn_to(&flow.wait);
                return S_FALSE;
            }
        }
        TDN_TIMER => {
            if let Some(page) = flow.finish() {
                turn_to(page);
            } else if flow.token.is(Token::COMMITTED) {
                send(TDM_ENABLE_BUTTON, IDCANCEL.0, 0);
            }
        }
        _ => {}
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_either_cancelled_or_committed() {
        let token = Token::default();
        assert!(token.commit() && token.commit() && !token.settle(Token::CANCELLED));
        let token = Token::default();
        assert!(token.settle(Token::CANCELLED) && !token.commit());
    }
}
