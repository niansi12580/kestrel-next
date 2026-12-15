use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WM_CHAR, WM_IME_COMPOSITION, WM_INPUT, WM_INPUTLANGCHANGEREQUEST, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN,
};

#[test]
fn only_chinese_input_languages_need_direct_input() {
    for locale in [
        0x08040804usize,
        0x04040404,
        0xe0010804,
        0x00000c04,
        0x00001004,
        0x00001404,
    ] {
        assert!(chinese(locale as HKL));
    }
    for locale in [
        0usize, 0x04090409, 0x08090809, 0x040c040c, 0x04110411, 0x04120412,
    ] {
        assert!(!chinese(locale as HKL));
    }
}

#[test]
fn prefer_installed_us_then_other_english_but_never_add_a_layout() {
    let cn = 0x08040804usize as HKL;
    let us = 0x04090409usize as HKL;
    let uk = 0x08090809usize as HKL;
    let fake = 0xe0120409usize as HKL;
    assert_eq!(english(&[cn, uk, us], |_| false), Some(us));
    assert_eq!(english(&[cn, fake, uk], |h| h == fake), Some(uk));
    assert_eq!(english(&[cn], |_| false), None);
    assert_eq!(english(&[], |_| false), None);
    assert_eq!(english(&[fake, cn], |_| true), None);
    let original = Session {
        hwnd: null_mut(),
        detached: null_mut(),
        switched: None,
    };
    assert!(original.still_selected(cn));
    assert!(!original.still_selected(us));
    let switched = Session {
        switched: Some((cn, us)),
        ..original
    };
    assert!(switched.still_selected(us));
    assert!(!switched.still_selected(uk));
    assert!(!switched.still_selected(0x04110411usize as HKL));
}

#[test]
fn never_swallow_game_input_or_an_unrelated_app_message() {
    for msg in [
        WM_CHAR,
        WM_KEYDOWN,
        WM_KEYUP,
        WM_SYSKEYDOWN,
        WM_INPUT,
        WM_INPUTLANGCHANGEREQUEST,
        WM_IME_COMPOSITION,
    ] {
        assert_eq!(action(msg, 0x57), Action::Ignore);
        assert!(!handle(1, msg, 0x57));
    }
    assert_eq!(action(REFRESH, 0), Action::Ignore);
    assert_eq!(action(REFRESH, COOKIE), Action::Check);
    assert_eq!(action(WM_IME_SETCONTEXT, 0), Action::Ignore);
    assert_eq!(action(WM_IME_SETCONTEXT, 1), Action::Later);
    assert_eq!(action(WM_INPUTLANGCHANGE, 0), Action::Later);
    assert_eq!(
        action(WM_IME_NOTIFY, IMN_SETOPENSTATUS as usize),
        Action::Later
    );
    assert_eq!(action(WM_SETFOCUS, 0), Action::Check);
    assert_eq!(action(WM_ACTIVATE, 0x10000), Action::Release);
    assert_eq!(action(WM_ACTIVATE, 1), Action::Later);
    assert_eq!(
        action(WM_SYSCOMMAND, SC_CLOSE as usize | 2),
        Action::Release
    );
    for msg in [
        WM_KILLFOCUS,
        WM_ACTIVATEAPP,
        WM_CLOSE,
        WM_DESTROY,
        WM_NCDESTROY,
    ] {
        assert_eq!(action(msg, 0), Action::Release);
        assert!(!handle(0, msg, 0));
    }
}

#[test]
#[ignore = "isolated Win32 thread with an active Chinese input locale; no game or visible windows"]
fn hidden_chinese_keyboard_round_trip() {
    // Run in a test process of its own. Use the title and fallback entry
    // points, two invisible windows and messages queued to those windows
    // alone. Never use SendInput, SetForegroundWindow or a global hook.
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                GetKeyboardLayout, MAPVK_VK_TO_VSC, MapVirtualKeyW, SetFocus,
            },
            WindowsAndMessaging::*,
        },
    };
    use windows_sys::core::w;

    thread_local! {
        static CHARS: Cell<usize> = const { Cell::new(0) };
        static COMPOSITIONS: Cell<u32> = const { Cell::new(0) };
        static FALLBACK: Cell<bool> = const { Cell::new(false) };
    }
    unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
        if msg == WM_CHAR && matches!(wp, 65 | 83 | 68 | 87 | 97 | 115 | 100 | 119) {
            CHARS.set(CHARS.get() + 1);
        }
        if msg == WM_IME_STARTCOMPOSITION || msg == WM_IME_COMPOSITION {
            COMPOSITIONS.set(COMPOSITIONS.get() + 1);
        }
        if FALLBACK.get() {
            return super::super::window_proc(
                windows::Win32::Foundation::HWND(h),
                msg,
                windows::Win32::Foundation::WPARAM(wp),
                windows::Win32::Foundation::LPARAM(lp),
            )
            .0;
        }
        if super::super::presentation_window_message(h as usize, msg, wp) {
            return 0;
        }
        // SAFETY: arguments came from this test class.
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }
    fn context(hwnd: HWND) -> HIMC {
        // SAFETY: used for identity comparison, no ownership transfer.
        unsafe {
            let himc = ImmGetContext(hwnd);
            if !himc.is_null() {
                ImmReleaseContext(hwnd, himc);
            }
            himc
        }
    }
    fn drain() {
        let mut msg = MSG::default();
        let mut count = 0;
        // SAFETY: only dispatch messages on the test's private UI thread.
        unsafe {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                count += 1;
                assert!(count < 1024, "unexpected recursive posting");
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    kn_core::logging::init();
    // SAFETY: all resources belong to this test thread, all windows are
    // created without WS_VISIBLE and destroyed on their owning thread.
    unsafe {
        let locale = GetKeyboardLayout(0);
        assert!(chinese(locale));
        let orig_foreground = GetForegroundWindow();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null_mut()),
            lpszClassName: w!("Kestrel.Input.Private.Test"),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let make = || {
            CreateWindowExW(
                0,
                class.lpszClassName,
                w!("Input test"),
                WS_POPUP,
                0,
                0,
                16,
                16,
                null_mut(),
                null_mut(),
                class.hInstance,
                null_mut(),
            )
        };
        let game = make();
        let other = make();
        assert!(!game.is_null() && !other.is_null());
        assert_eq!(IsWindowVisible(game) | IsWindowVisible(other), 0);
        let orig = context(game);
        let helper = context(other);
        assert!(!orig.is_null() && !helper.is_null());
        let bypass = enabled();
        println!(
            "original={:04x} loaded_english={} enabled={bypass}",
            locale as usize & 0xffff,
            loaded_english().is_some()
        );
        let shown = &super::super::SHOWN_IN;
        assert_eq!(shown.load(Ordering::Acquire), 0);
        // First focus occurs before DXGI has found the title window.
        SetFocus(game);
        drain();
        assert_eq!(GetFocus(), game);
        assert_eq!(context(game), orig);
        shown.store(game as usize, Ordering::Release);
        post(game as usize);
        drain();
        assert_eq!(context(game).is_null(), bypass);
        assert_eq!(context(other), helper);
        for fallback in [false, true] {
            FALLBACK.set(fallback);
            for _ in 0..6 {
                // A queued refresh may arrive AFTER switching away.
                post(game as usize);
                SetFocus(other);
                drain();
                assert_eq!(GetFocus(), other);
                assert_eq!(GetKeyboardLayout(0), locale);
                assert_eq!(context(other), helper);
                assert_eq!(context(game), orig);
                SetFocus(game);
                drain();
                assert_eq!(GetFocus(), game);
                assert_eq!(context(game).is_null(), bypass);
                assert_eq!(context(other), helper);
                if bypass {
                    for key in b"WASD" {
                        let scan = MapVirtualKeyW(u32::from(*key), MAPVK_VK_TO_VSC);
                        let flags = ((scan as isize) << 16) | 1;
                        assert_ne!(PostMessageW(game, WM_KEYDOWN, usize::from(*key), flags), 0);
                        assert_ne!(
                            PostMessageW(game, WM_KEYUP, usize::from(*key), flags | (3 << 30)),
                            0
                        );
                    }
                    drain();
                    assert!(context(game).is_null());
                }
            }
        }
        assert_eq!(CHARS.get(), if bypass { 48 } else { 0 });
        assert_eq!(COMPOSITIONS.get(), 0);
        if bypass {
            // Model a late context reassociation, then a layout change.
            ImmAssociateContext(game, orig);
            assert!(!context(game).is_null());
            assert!(!handle(game as usize, WM_INPUTLANGCHANGE, 0));
            drain();
            assert!(context(game).is_null());
        }
        for (msg, wp) in [
            (WM_ACTIVATE, 0),
            (WM_ACTIVATEAPP, 0),
            (WM_SYSCOMMAND, SC_CLOSE as usize),
        ] {
            assert!(!handle(game as usize, msg, wp));
            assert_eq!(context(game), orig);
            assert_eq!(GetKeyboardLayout(0), locale);
            SetFocus(other);
            SetFocus(game);
            drain();
            assert_eq!(context(game).is_null(), bypass);
        }
        // A replacement HWND on the same thread leaves no stale binding.
        shown.store(other as usize, Ordering::Release);
        post(game as usize);
        drain();
        assert_eq!(context(game), orig);
        shown.store(game as usize, Ordering::Release);
        post(game as usize);
        drain();
        assert_eq!(context(game).is_null(), bypass);
        assert!(!handle(game as usize, WM_CLOSE, 0));
        assert_eq!(context(game), orig);
        assert_eq!(GetKeyboardLayout(0), locale);
        SetFocus(other);
        shown.store(0, Ordering::Release);
        assert_ne!(DestroyWindow(game), 0);
        assert_ne!(DestroyWindow(other), 0);
        UnregisterClassW(class.lpszClassName, class.hInstance);
        println!(
            "PASS hidden title + fallback: 12 switches, {} WASD characters, {} compositions; original HIMC/HKL restored; other HIMC untouched; foreground unchanged={}",
            CHARS.get(),
            COMPOSITIONS.get(),
            orig_foreground == GetForegroundWindow()
        );
    }
}
