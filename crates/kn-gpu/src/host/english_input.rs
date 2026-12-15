//! Keep Chinese IME composition out of gameplay, not out of Windows.
//!
//! The presenter may be the title's window or our fallback window. Both
//! run this on their own message thread. The render thread only posts a
//! refresh, since focus can predate both subclassing and swap creation.
use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::{
    Foundation::HWND,
    System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
    UI::{
        Input::{
            Ime::{
                HIMC, IMN_SETOPENSTATUS, ImmAssociateContext, ImmGetContext, ImmIsIME,
                ImmReleaseContext,
            },
            KeyboardAndMouse::{
                ActivateKeyboardLayout, GetFocus, GetKeyboardLayout, GetKeyboardLayoutList, HKL,
            },
        },
        WindowsAndMessaging::{
            GetWindowThreadProcessId, PostMessageW, SC_CLOSE, WA_INACTIVE, WM_ACTIVATE,
            WM_ACTIVATEAPP, WM_APP, WM_CLOSE, WM_DESTROY, WM_IME_NOTIFY, WM_IME_SETCONTEXT,
            WM_INPUTLANGCHANGE, WM_KILLFOCUS, WM_NCDESTROY, WM_SETFOCUS, WM_SYSCOMMAND,
        },
    },
};

// Adjacent to WM_APP_BORDERLESS. Only consume a post carrying our cookie.
const REFRESH: u32 = WM_APP + 0x4d;
const COOKIE: usize = 0x4b4e494d;
const LANG_CHINESE: usize = 4;
const LANG_ENGLISH: usize = 9;
const US: usize = 0x0409;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !kn_core::env_var("KN_KEEP_IME").is_ok_and(|v| v.trim() == "1") && !super::on_wine()
    })
}

fn chinese(layout: HKL) -> bool {
    // PRIMARYLANGID(LOWORD(hkl)), also for traditional Chinese and
    // systems where the modern TSF keyboard is not an IMM IME.
    layout as usize & 0x3ff == LANG_CHINESE
}

fn english(layouts: &[HKL], is_ime: impl Fn(HKL) -> bool) -> Option<HKL> {
    layouts
        .iter()
        .copied()
        .filter(|&h| h as usize & 0x3ff == LANG_ENGLISH && !is_ime(h))
        .min_by_key(|&h| (h as usize & 0xffff) != US)
}

fn loaded_english() -> Option<HKL> {
    // Never install or load a layout. Windows 8+ can turn a load into
    // a system-wide change. A Chinese-only system gets direct input below.
    let mut list = [null_mut(); 64];
    // SAFETY: list has room for precisely the requested number of handles.
    let n = unsafe { GetKeyboardLayoutList(list.len() as i32, list.as_mut_ptr()) };
    english(&list[..(n.max(0) as usize).min(list.len())], |h| {
        // SAFETY: a handle just enumerated on this desktop.
        unsafe { ImmIsIME(h) != 0 }
    })
}

fn attached(hwnd: HWND) -> bool {
    // SAFETY: queried on the HWND's thread. ImmGetContext is a loan,
    // unlike the association returned by ImmAssociateContext.
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_null() {
            return false;
        }
        ImmReleaseContext(hwnd, context);
        true
    }
}

#[derive(Clone, Copy)]
struct Session {
    hwnd: HWND,
    detached: HIMC,
    switched: Option<(HKL, HKL)>,
}

impl Session {
    fn enter(hwnd: HWND, original: HKL) -> Self {
        // The default HIMC can be shared by other windows of the same
        // thread. Disassociate just this one; never change the shared
        // context's open/conversion flags, or synthesize Shift/Win+Space.
        // SAFETY: the focused, live game HWND belongs to this thread.
        let detached = unsafe { ImmAssociateContext(hwnd, null_mut()) };
        let mut switched = None;
        if let Some(wanted) = loaded_english() {
            // SAFETY: select an installed keyboard on this thread only.
            // No KLF_SETFORPROCESS, KLF_REORDER or persistent preference.
            let before = unsafe { ActivateKeyboardLayout(wanted, 0) };
            if !before.is_null() && before != wanted {
                switched = Some((before, wanted));
            }
        }
        let mut state = Self {
            hwnd,
            detached,
            switched,
        };
        state.ensure_direct();
        let direct = !attached(hwnd);
        // SAFETY: query our thread's current input locale.
        let now = unsafe { GetKeyboardLayout(0) };
        tracing::info!(
            original = format_args!("{:04x}", original as usize & 0xffff),
            current = format_args!("{:04x}", now as usize & 0xffff),
            english_layout = switched.is_some(),
            direct_input = direct,
            "game input: Chinese IME bypass on focus"
        );
        state
    }

    fn ensure_direct(&mut self) {
        // TSF can reassociate on activation or a language change. Keep
        // the first association so the original owner gets it back.
        if attached(self.hwnd) {
            // SAFETY: called only for our own focused presentation HWND.
            let prior = unsafe { ImmAssociateContext(self.hwnd, null_mut()) };
            if self.detached.is_null() {
                self.detached = prior;
            }
        }
    }

    // A manual change to e.g. a Japanese input method while playing
    // must be respected, including the new context's composition UI.
    fn still_selected(&self, current: HKL) -> bool {
        chinese(current) || self.switched.is_some_and(|(_, chosen)| chosen == current)
    }

    fn leave(self) {
        // SAFETY: still in the window procedure, before destruction. Do
        // not replace a layout or association chosen since our last switch.
        unsafe {
            if let Some((before, chosen)) = self.switched
                && GetKeyboardLayout(0) == chosen
            {
                ActivateKeyboardLayout(before, 0);
            }
            if !self.detached.is_null() && !attached(self.hwnd) {
                ImmAssociateContext(self.hwnd, self.detached);
            }
        }
        tracing::info!("game input: released English input");
    }
}

thread_local! {
    static HELD: Cell<Option<Session>> = const { Cell::new(None) };
    // Both IMM and layout activation can synchronously reenter the proc.
    static CHANGING: Cell<bool> = const { Cell::new(false) };
}

/// Called when DXGI publishes or replaces the presentation HWND. The
/// previous owner can restore itself even if its focus message was missed.
pub(super) fn post(hwnd: usize) {
    if hwnd != 0 && enabled() {
        let mut owner = 0;
        // SAFETY: a previous swap-chain HWND could already be gone.
        if unsafe {
            GetWindowThreadProcessId(hwnd as HWND, &mut owner) == 0
                || owner != GetCurrentProcessId()
        } {
            return;
        }
        // SAFETY: no pointer payload, and no blocking cross-thread call.
        if unsafe { PostMessageW(hwnd as HWND, REFRESH, COOKIE, 0) } == 0 {
            tracing::debug!("game input: postponed until the next focus change");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Ignore,
    Later,
    Check,
    Release,
}

fn action(message: u32, wp: usize) -> Action {
    match message {
        REFRESH if wp == COOKIE => Action::Check,
        WM_SETFOCUS => Action::Check,
        WM_IME_SETCONTEXT if wp != 0 => Action::Later,
        WM_IME_NOTIFY if wp == IMN_SETOPENSTATUS as usize => Action::Later,
        WM_INPUTLANGCHANGE => Action::Later,
        WM_ACTIVATE if wp & 0xffff == WA_INACTIVE as usize => Action::Release,
        WM_ACTIVATEAPP if wp == 0 => Action::Release,
        WM_ACTIVATE | WM_ACTIVATEAPP => Action::Later,
        WM_KILLFOCUS | WM_CLOSE | WM_DESTROY | WM_NCDESTROY => Action::Release,
        WM_SYSCOMMAND if wp & 0xfff0 == SC_CLOSE as usize => Action::Release,
        _ => Action::Ignore,
    }
}

pub(super) fn handle(hwnd: usize, message: u32, wp: usize) -> bool {
    let op = action(message, wp);
    if op == Action::Ignore || hwnd == 0 {
        return false;
    }
    let ours = message == REFRESH;
    let shown = || hwnd == super::SHOWN_IN.load(std::sync::atomic::Ordering::Acquire);
    let window = hwnd as HWND;
    if !enabled() || CHANGING.get() || (!shown() && HELD.get().is_none_or(|s| s.hwnd != window)) {
        return false;
    }
    // SAFETY: a plain handle query. Also rejects the render thread's
    // synthetic close notification for an already destroyed window.
    if unsafe { GetWindowThreadProcessId(window, null_mut()) != GetCurrentThreadId() } {
        return false;
    }
    if op == Action::Later && shown() {
        post(hwnd);
        return false;
    }
    // SAFETY: GetFocus only sees the calling thread's input queue. An
    // old post after Alt+Tab cannot activate the background window.
    let focused = || shown() && unsafe { GetFocus() == window };
    CHANGING.set(true);
    let mut saved = HELD.take();
    if op == Action::Check && focused() {
        if let Some(old) = saved
            && old.hwnd != window
        {
            old.leave();
            saved = None;
        }
        // SAFETY: read only this window thread's keyboard layout.
        let current = unsafe { GetKeyboardLayout(0) };
        if let Some(s) = &mut saved {
            if s.still_selected(current) {
                s.ensure_direct();
            } else {
                s.leave();
                saved = None;
            }
        } else if chinese(current) {
            saved = Some(Session::enter(window, current));
        }
        // Activation and IMM can have changed focus reentrantly.
        if !focused()
            && let Some(s) = saved.take()
        {
            s.leave();
        }
    } else if let Some(s) = saved
        && s.hwnd == window
    {
        s.leave();
        saved = None;
    }
    HELD.set(saved);
    CHANGING.set(false);
    // All normal focus, text, hotkey and raw input messages must reach
    // the original title procedure and the existing keyboard handlers.
    ours
}

#[cfg(test)]
mod tests;
