// Reuse the project artwork, not the title manifest or an external .ico.
// Downsample premultiplied RGBA and convert to straight BGRA for Win32.
fn kn_icon(size: u32) -> Result<isize, String> {
    let pixels = include_bytes!("../panels/overlay/kn-eagle.rgba");
    if !(16..=512).contains(&size) {
        return Err("icon size".into());
    }
    let w = size as usize;
    let h = (w * 120 + 72) / 144;
    let mut out = vec![0u8; w * w * 4];
    for j in 0..h {
        for i in 0..w {
            let mut sum = [0u32; 4];
            let mut count = 0;
            for y in j * 120 / h..((j + 1) * 120).div_ceil(h) {
                for x in i * 144 / w..((i + 1) * 144).div_ceil(w) {
                    let p = &pixels[4 * (y * 144 + x)..][..4];
                    for c in 0..4 {
                        sum[c] += u32::from(p[c]);
                    }
                    count += 1;
                }
            }
            let idx = 4 * ((j + (w - h) / 2) * w + i);
            if sum[3] > 0 {
                for c in 0..3 {
                    out[idx + c] = ((sum[2 - c] * 255 + sum[3] / 2) / sum[3]).min(255) as u8;
                }
                out[idx + 3] = ((sum[3] + count / 2) / count) as u8;
            }
        }
    }
    make_icon(&out, size)
}

/// Called on the thread that just created this HWND. The artwork is embedded;
/// no file I/O or background thread is needed before the first Alt+Tab.
pub(crate) fn kn_dress(window: HWND) -> Result<(), String> {
    // The same process-lifetime icons may be referenced by both windows. Do
    // not destroy a previous WM_SETICON result (it may belong to the class).
    static ICONS: std::sync::Mutex<Vec<(u32, isize)>> = std::sync::Mutex::new(Vec::new());
    // SAFETY: only the calling thread's own newly created window.
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    for (which, metric) in [
        (wm::ICON_BIG, wm::SM_CXICON),
        (wm::ICON_SMALL, wm::SM_CXSMICON),
    ] {
        // SAFETY: metrics for the target window's DPI.
        let size = unsafe { GetSystemMetricsForDpi(metric, dpi) }.clamp(16, 512) as u32;
        let handle = {
            let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&(_, handle)) = icons.iter().find(|&&(n, _)| n == size) {
                handle
            } else {
                let handle = kn_icon(size)?;
                icons.push((size, handle));
                handle
            }
        };
        // SAFETY: current-thread HWND, no borrowed data or outstanding locks.
        unsafe {
            wm::SendMessageW(window, wm::WM_SETICON, which as WPARAM, handle);
            if wm::SendMessageW(window, wm::WM_GETICON, which as WPARAM, 0) != handle {
                return Err(format!("icon {which} not applied"));
            }
        }
    }
    tracing::info!("KN_NATIVE_WINDOW icon=eagle big=true small=true dpi={dpi}");
    Ok(())
}

#[cfg(test)]
#[test]
fn kn_lab_hidden_task_switcher_identity() {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: one private, non-visible STATIC window owned by this test thread.
    unsafe {
        let window = CreateWindowExA(
            0,
            c"STATIC".as_ptr().cast(),
            super::super::window::KN_TITLE.as_ptr().cast(),
            WS_POPUP,
            0,
            0,
            192,
            108,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!window.is_null());
        let mut title = [0u16; 64];
        let n = GetWindowTextW(window, title.as_mut_ptr(), 64);
        assert_eq!(
            String::from_utf16_lossy(&title[..n as usize]),
            "Kestrel-Next"
        );
        kn_dress(window).unwrap();
        let icons =
            || [ICON_BIG, ICON_SMALL].map(|n| SendMessageW(window, WM_GETICON, n as usize, 0));
        let first = icons();
        assert!(first.iter().all(|h| *h != 0));
        kn_dress(window).unwrap();
        assert_eq!(icons(), first);
        assert_eq!(IsWindowVisible(window), 0);
        DestroyWindow(window);
        eprintln!(
            "KN_SWITCHER_TEST caption=Kestrel-Next big=eagle small=eagle reused=true visible=false"
        );
    }
}
