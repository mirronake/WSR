use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, NotificationKind_Other,
    NotificationProcessing_MostRecent, ProviderOptions, ProviderOptions_ServerSideProvider,
    ProviderOptions_UseComThreading, UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_HasKeyboardFocusPropertyId,
    UIA_HelpTextPropertyId, UIA_IsKeyboardFocusablePropertyId, UIA_NamePropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID,
    UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseNotificationEvent, UiaReturnRawElementProvider,
    UiaRootObjectId,
};
use windows::core::{BSTR, Error, IUnknown, Result, implement};

use crate::view;

thread_local! {
    static ASKED: Cell<bool> = const { Cell::new(false) };
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
}

#[implement(IRawElementProviderSimple, Agile = false)]
struct Field(HWND);

impl IRawElementProviderSimple_Impl for Field_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(Error::empty())
    }

    #[allow(non_upper_case_globals)]
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_ControlTypePropertyId => VARIANT::from(UIA_EditControlTypeId.0),
            UIA_NamePropertyId => VARIANT::from(view::prompt()),
            UIA_HelpTextPropertyId => LAST.with_borrow(|last| VARIANT::from(last.as_str())),
            UIA_IsKeyboardFocusablePropertyId | UIA_HasKeyboardFocusPropertyId => VARIANT::from(true),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.0) }
    }
}

pub fn describe(window: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if lparam.0 as i32 != UiaRootObjectId {
        return None;
    }
    ASKED.set(true);
    let field: IRawElementProviderSimple = Field(window).into();
    Some(unsafe { UiaReturnRawElementProvider(window, wparam, lparam, &field) })
}

pub fn forget() {
    LAST.take();
}

pub fn say(window: HWND, text: impl FnOnce() -> String) {
    if !ASKED.get() || !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    let text = text();
    if LAST.replace(text.clone()) == text || text.is_empty() {
        return;
    }
    let field: IRawElementProviderSimple = Field(window).into();
    let _ = unsafe {
        UiaRaiseNotificationEvent(
            &field,
            NotificationKind_Other,
            NotificationProcessing_MostRecent,
            &BSTR::from(text.as_str()),
            &BSTR::from("WSR.Row"),
        )
    };
}
