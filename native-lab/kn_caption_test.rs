// Check the production message path. The first HWND represents our main
// window, the second an unrelated one. Both are private, never shown.
#[cfg(test)]
#[test]
fn kn_lab_only_our_window_keeps_its_name() {
    use std::ptr::{null, null_mut};
    // SAFETY: this thread owns the two invisible windows. No engine entry.
    unsafe {
        let [mine, other] = [0, 1].map(|_| {
            CreateWindowExA(
                0,
                c"STATIC".as_ptr().cast(),
                KN_TITLE.as_ptr().cast(),
                WS_POPUP,
                0,
                0,
                128,
                72,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        });
        assert!(!mine.is_null() && !other.is_null());
        WINDOW
            .compare_exchange(0, mine as isize, Release, Acquire)
            .unwrap();
        let set = |w| procedure(w, WM_SETTEXT, 0, c"Americas".as_ptr() as isize);
        let results = [mine, other].map(set);
        WINDOW.store(0, Release);
        let titles = [mine, other].map(|w| {
            let mut buf = [0u16; 64];
            let n = GetWindowTextW(w, buf.as_mut_ptr(), 64);
            assert_eq!(IsWindowVisible(w), 0);
            DestroyWindow(w);
            String::from_utf16_lossy(&buf[..n as usize])
        });
        assert!(results.iter().all(|r| *r != 0));
        assert_eq!(titles, ["Kestrel-Next", "Americas"]);
        eprintln!("KN_CAPTION_TEST reset=Americas kept=Kestrel-Next other=unchanged visible=false");
    }
}
