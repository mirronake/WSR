use std::cell::Cell;

use windows::Win32::Foundation::{LPARAM, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    IDC_ARROW, IDC_IBEAM, LoadCursorW, SPI_GETWHEELSCROLLLINES, SetCursor, WHEEL_DELTA,
};

use super::handle::window;
use super::{actions, animations, blink, glide, hide, repaint, scale, search, send_more, system, view};
use crate::clipboard;
use crate::edit::{self, Step};
use crate::launch::How;
use crate::query::Filter;
use crate::view::{Target, View};

thread_local! {
    static PRESSED: Cell<Option<Target>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
}

fn held(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(i32::from(vk.0)) < 0 }
}

pub fn key(vk: VIRTUAL_KEY) {
    let (ctrl, shift, alt) = (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
    blink();
    if view(|v| v.menu_open()) {
        match vk {
            VK_UP | VK_DOWN => {
                view(|v| v.menu_walk(if vk == VK_UP { -1 } else { 1 }));
                return repaint();
            }
            VK_RETURN if !ctrl && !alt => return actions::choose(None),
            VK_SHIFT | VK_CONTROL | VK_MENU => return,
            _ => {
                view(View::close_menu);
                repaint();
                if vk == VK_ESCAPE || vk == VK_APPS {
                    return;
                }
            }
        }
    }
    let step = if ctrl { Step::Word } else { Step::Char };
    let ctrl_only = ctrl && !alt;
    let mut edited = false;
    match vk {
        VK_ESCAPE => return hide(),
        VK_RETURN if alt => return actions::open(How::Properties),
        VK_RETURN if ctrl && shift => return actions::open(How::Admin),
        VK_RETURN if ctrl => return actions::run(Target::Folder),
        VK_RETURN => return actions::open(How::Open),
        VK_UP => view(|v| v.walk(-1)),
        VK_DOWN => view(|v| v.walk(1)),
        VK_PRIOR => view(|v| v.walk(-v.page())),
        VK_NEXT => view(|v| v.walk(v.page())),
        VK_LEFT => view(|v| v.edit.step(step, false, shift)),
        VK_RIGHT => view(|v| v.edit.step(step, true, shift)),
        VK_HOME => view(|v| v.edit.step(Step::All, false, shift)),
        VK_END => view(|v| v.edit.step(Step::All, true, shift)),
        VK_BACK | VK_DELETE => {
            view(|v| v.edit.delete(step, vk == VK_DELETE));
            edited = true;
        }
        VK_TAB => {
            view(|v| {
                let all = Filter::ALL;
                let at = all.iter().position(|f| *f == v.filter).unwrap_or(0);
                v.filter = all[(at + if shift { all.len() - 1 } else { 1 }) % all.len()];
            });
            edited = true;
        }
        VK_APPS => {
            view(|v| v.open_row_menu(None));
            return repaint();
        }
        VK_A if ctrl_only => view(|v| v.edit.select_all()),
        VK_E if ctrl_only => return actions::run(Target::Everything),
        VK_C if ctrl_only => match selected() {
            Some(text) => drop(clipboard::copy(&text)),
            None => actions::run(Target::CopyPath),
        },
        VK_X if ctrl_only => {
            edited = selected().is_some_and(|text| clipboard::copy(&text));
            if edited {
                view(|v| v.edit.insert(""));
            }
        }
        VK_V if ctrl_only => edited = paste(),
        _ => return,
    }
    if edited {
        search();
    } else {
        glide(animations());
    }
}

fn selected() -> Option<String> {
    Some(view(|v| v.edit.selected().to_owned())).filter(|text| !text.is_empty())
}

pub fn paste() -> bool {
    let text = clipboard::paste();
    text.map(|text| view(|v| v.edit.insert(&text))).is_some()
}

pub fn character(unit: u16) {
    if let Some(text) = edit::glue(unit).filter(|text| !text.is_empty()) {
        view(|v| v.edit.insert(&text));
        blink();
        search();
    }
}

pub fn compose() {
    let ((x, y), scale) = view(|v| (v.caret_place(), v.scale));
    let below = |down: f32| POINT { x: (x * scale) as i32, y: ((y + down) * scale) as i32 };
    let word = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: below(0.0), ..Default::default() };
    let choices = CANDIDATEFORM { dwStyle: CFS_CANDIDATEPOS, ptCurrentPos: below(28.0), ..Default::default() };
    unsafe {
        let context = ImmGetContext(window());
        let _ = ImmSetCompositionWindow(context, &word);
        let _ = ImmSetCandidateWindow(context, &choices);
        let _ = ImmReleaseContext(window(), context);
    }
}

fn point(lparam: LPARAM) -> (f32, f32) {
    let scale = scale();
    (f32::from(lparam.0 as i16) / scale, f32::from((lparam.0 >> 16) as i16) / scale)
}

pub fn mouse_move(lparam: LPARAM, pressed: bool) {
    if !TRACKING.replace(true) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: window(),
            dwHoverTime: 0,
        };
        let _ = unsafe { TrackMouseEvent(&mut track) };
    }
    let (x, y) = point(lparam);
    let changed = view(|v| match PRESSED.get() {
        Some(Target::Scrollbar) if pressed => {
            v.drag_to(y);
            true
        }
        Some(Target::Field) if pressed => {
            v.edit.caret = v.caret_at(x);
            true
        }
        _ => v.mouse_at((x, y)),
    });
    if changed {
        cursor();
        repaint();
        send_more();
    }
}

pub fn mouse_leave() {
    TRACKING.set(false);
    view(|v| v.point_at(None));
    repaint();
}

pub fn mouse_down(lparam: LPARAM) {
    let (x, y) = point(lparam);
    let target = view(|v| v.hit(x, y));
    if target.is_none() && view(|v| v.menu_open()) {
        view(View::close_menu);
        return repaint();
    }
    PRESSED.set(target);
    unsafe { SetCapture(window()) };
    match target {
        Some(Target::Field) => {
            view(|v| {
                v.edit.caret = v.caret_at(x);
                if !held(VK_SHIFT) {
                    v.edit.anchor = v.edit.caret;
                }
            });
            blink();
        }
        Some(Target::Scrollbar) => {
            view(|v| v.grab(y));
            send_more();
        }
        Some(Target::Row(i)) => {
            view(|v| v.select(i));
            if view(|v| v.pick().is_none()) {
                PRESSED.set(None);
            }
        }
        _ => return,
    }
    repaint();
}

pub fn mouse_up(lparam: LPARAM) {
    let (x, y) = point(lparam);
    view(View::release);
    let pressed = PRESSED.take();
    let _ = unsafe { ReleaseCapture() };
    if let Some(target) = pressed.filter(|p| view(|v| v.hit(x, y)) == Some(*p)) {
        actions::run(target);
    }
}

pub fn right_click(lparam: LPARAM) {
    let (x, y) = point(lparam);
    view(|v| {
        if v.menu_open() && v.hit(x, y).is_some() {
            return;
        }
        v.close_menu();
        if let Some(Target::Row(i)) = v.hit(x, y) {
            v.select(i);
            v.open_row_menu(Some((x, y)));
        }
        repaint();
    });
}

pub fn wheel(turned: i16, lparam: LPARAM) {
    let mut lines = 3u32;
    system(SPI_GETWHEELSCROLLLINES, &mut lines);
    let mut at = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
    let _ = unsafe { ScreenToClient(window(), &mut at) };
    view(|v| {
        v.close_menu();
        v.wheel(-f32::from(turned) / WHEEL_DELTA as f32, lines, (at.x as f32 / v.scale, at.y as f32 / v.scale));
    });
    glide(animations());
}

pub fn cursor() {
    let field = view(|v| v.hover == Some(Target::Field));
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, if field { IDC_IBEAM } else { IDC_ARROW }) {
            SetCursor(Some(cursor));
        }
    }
}
