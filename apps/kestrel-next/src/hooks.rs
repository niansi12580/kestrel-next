//! Hooks in the title's own code, placed before it runs: the table for
//! the build is `kn_game::hooks`, the detours are the loader's, and
//! what a hook learns goes to the graphics side.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

static FENCE_WAIT_ORIG: AtomicUsize = AtomicUsize::new(0);
static DEFAULT_COMPARE: AtomicUsize = AtomicUsize::new(0);
static FALLBACKS: AtomicU64 = AtomicU64::new(0);
static FAST_HITS: AtomicU64 = AtomicU64::new(0);
static SPIN_HITS: AtomicU64 = AtomicU64::new(0);
static WAKE_HITS: AtomicU64 = AtomicU64::new(0);
static TIMEOUT_HITS: AtomicU64 = AtomicU64::new(0);
static TIMEOUTS: AtomicU64 = AtomicU64::new(0);

/// Installs the native fence wait on the supported retail build unless disabled via KN_OPT_FENCE_WAIT=0.
pub fn fence_wait(blake3_hex: &str, base: usize) {
    if !kn_gpu::opt_fence_wait() {
        return;
    }
    let Some(hook) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.fence_wait) else {
        tracing::debug!("hook: fence wait is unavailable for this build");
        return;
    };
    DEFAULT_COMPARE.store(base + hook.default_compare, Ordering::Relaxed);
    let f = hook.wait;
    // SAFETY: this build's entry and signature are known, and the title
    // has not started yet.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            fence_wait_detour as *const () as usize,
            &FENCE_WAIT_ORIG,
        )
    } {
        Ok(()) => tracing::info!("hook: installed title fence wait"),
        Err(error) => tracing::warn!(%error, "hook: could not install title fence wait"),
    }
}

#[repr(C)]
struct FenceDesc {
    context: usize,
    compare: usize,
}

fn fence_reached(observed: u64, expected: u64) -> bool {
    observed.wrapping_sub(expected) & 0x0080_0000_0000_0000 == 0
}

extern "system" fn fence_wait_detour(
    obj: *const c_void,
    expected: u64,
    desc: *const FenceDesc,
    mode: u8,
) {
    let fallback = || {
        FALLBACKS.fetch_add(1, Ordering::Relaxed);
        type Original = extern "system" fn(*const c_void, u64, *const FenceDesc, u8);
        // SAFETY: the installed detour saved the original with this ABI.
        let original: Original =
            unsafe { std::mem::transmute(FENCE_WAIT_ORIG.load(Ordering::Acquire)) };
        original(obj, expected, desc, mode);
    };
    if obj.is_null() || desc.is_null() {
        return fallback();
    }
    // SAFETY: the title passes a live descriptor for this call.
    let desc = unsafe { &*desc };
    if desc.context != 0 || desc.compare != DEFAULT_COMPARE.load(Ordering::Relaxed) {
        return fallback();
    }
    type Address = extern "system" fn(*const c_void) -> u64;
    // SAFETY: the title's live fence object has an address method at slot 12.
    let get_address: Address = unsafe {
        let vtable = *obj.cast::<*const usize>();
        std::mem::transmute(*vtable.add(0x60 / size_of::<usize>()))
    };
    let addr = get_address(obj);
    if addr == 0 || addr & 7 != 0 {
        return fallback();
    }
    // SAFETY: the fence owns this aligned qword throughout the call.
    let value = unsafe { &*(addr as *const AtomicU64) };
    let mut observed = value.load(Ordering::Acquire);
    if observed == u64::MAX {
        return fallback();
    }
    if fence_reached(observed, expected) {
        FAST_HITS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    for _ in 0..64 {
        std::hint::spin_loop();
        observed = value.load(Ordering::Acquire);
        if observed == u64::MAX {
            return fallback();
        }
        if fence_reached(observed, expected) {
            SPIN_HITS.fetch_add(1, Ordering::Relaxed);
            return;
        }
    }
    loop {
        // SAFETY: `addr` is an aligned live fence qword and `observed` is a local u64.
        let woken = unsafe {
            kn_gpu::fence::wait_on_address(
                addr as *const c_void,
                (&raw const observed).cast(),
                8,
                1,
            )
        };
        observed = value.load(Ordering::Acquire);
        if observed == u64::MAX {
            return fallback();
        }
        if fence_reached(observed, expected) {
            let hit = if woken { &WAKE_HITS } else { &TIMEOUT_HITS };
            let hits = hit.fetch_add(1, Ordering::Relaxed) + 1;
            if hits == 1 || (hits >= 64 && hits.is_power_of_two()) || hits.is_multiple_of(4096) {
                tracing::info!(
                    fast_hits = FAST_HITS.load(Ordering::Relaxed),
                    spin_hits = SPIN_HITS.load(Ordering::Relaxed),
                    wake_hits = WAKE_HITS.load(Ordering::Relaxed),
                    timeout_hits = TIMEOUT_HITS.load(Ordering::Relaxed),
                    timeouts = TIMEOUTS.load(Ordering::Relaxed),
                    fallbacks = FALLBACKS.load(Ordering::Relaxed),
                    "hook: title fence wait counters"
                );
            }
            return;
        }
        if !woken {
            TIMEOUTS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod fence_wait_tests {
    use super::fence_reached;

    #[test]
    fn fence_wait_uses_the_titles_wrapping_comparison() {
        assert!(fence_reached(42, 42));
        assert!(!fence_reached(41, 42));
        assert!(fence_reached(1, u64::MAX - 1));
        assert!(!fence_reached(0x0080_0000_0000_0000, 0));
    }
}

/// Patches the title's constant buffer uploads in the image at `base` to
/// allocate on 256 bytes of the transient pool, if it is a build we have
/// them for (`kn_game::hooks::Hooks::constant_alignments`): a table's
/// constant view in the fed graphics heap is then on 256 bytes of its card
/// buffer, and bound where it is with no copy where no heap view reads it
/// (`kn_gpu`'s `draw::table_constants`). Without them such a view is
/// copied into the list's scratch memory there, as any view off 256 bytes
/// is. Call before the title runs.
pub fn constant_uploads(blake3_hex: &str, base: usize) {
    let Some(hooks) = kn_game::hooks::hooks(blake3_hex).filter(|h| !h.constant_alignments.is_empty()) else {
        tracing::warn!("hook: none for this build (constant buffer uploads): tables' constant views are copied");
        return;
    };
    let placed = hooks
        .constant_alignments
        .iter()
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet; `mov r8d, 10h` becomes
        // `mov r8d, 100h`.
        .filter(|&&rva| match unsafe {
            kn_loader::patch(base + rva, &[0x41, 0xB8, 0x10, 0, 0, 0], &[0x41, 0xB8, 0, 1, 0, 0])
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("hook: constant alignment at title+{rva:#x} not patched: {e}");
                false
            }
        })
        .count();
    tracing::debug!(
        "hook: {placed} of {} constant buffer uploads allocate on 256 bytes of the transient pool (bound in place)",
        hooks.constant_alignments.len()
    );
}

/// Whether the title is in its mode without an audio output, as the last
/// [`audio_output_mode`] saw it.
static AUDIO_NO_OUTPUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Entered at `aud_engine_set_no_output_q(engine, on)`: says when the title
/// gives up on an audio output, and when it has one again after that.
unsafe extern "C" fn audio_output_mode(regs: *mut kn_loader::callhook::Regs) {
    // SAFETY: the thunk passes its saved registers.
    let on = unsafe { (*regs).rdx } & 0xFF != 0;
    let was = AUDIO_NO_OUTPUT.swap(on, Ordering::Relaxed);
    if on && !was {
        tracing::warn!(
            "audio: the title found no audio output it could use and runs without sound (it may stay silent until the playback device changes or the game restarts)"
        );
    } else if !on && was {
        tracing::info!("audio: the title has an output again");
    }
}

/// Points the early return of the title's audio mix, taken when it has no
/// output stream, at the function's own exit that gives the stream
/// manager's lock back, and says when the title runs without an output
/// (`kn_game::hooks::AudioMixUnlock`), if it is a build we have them
/// for. Without the first, once the title's setup of the playback device
/// has failed the audio thread waits for the lock forever and the title
/// breaks when an effect command buffer is full. Call before the title
/// runs.
pub fn audio_mix_unlock(blake3_hex: &str, base: usize) {
    log_default_audio_output();
    let Some(p) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.audio_mix_unlock.as_ref()) else {
        tracing::warn!(
            "hook: none for this build (audio mix lock): without a playback device the title's audio stalls and it breaks"
        );
        return;
    };
    let f = &p.no_output;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet; `hook_entry` checks the prologue,
    // which is whole instructions without a relative operand.
    if let Err(e) = unsafe { kn_loader::callhook::hook_entry(base + f.rva, f.entry, audio_output_mode) } {
        tracing::warn!("hook: audio output mode not watched: {e}");
    }
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`; a read of its code.
    let tail = unsafe { std::slice::from_raw_parts((base + p.tail) as *const u8, p.tail_bytes.len()) };
    if tail != p.tail_bytes {
        tracing::warn!(
            "hook: audio mix lock not patched: the unlocking exit at title+{:#x} is {tail:02x?}, expected {:02x?}",
            p.tail,
            p.tail_bytes
        );
        return;
    }
    let Some(new) = p.patched() else {
        tracing::warn!("hook: audio mix lock not patched: the unlocking exit is out of a jump's reach");
        return;
    };
    // SAFETY: as above, and no title code runs yet; a `je rel32` becomes
    // one of the same length to another exit of the same function.
    match unsafe { kn_loader::patch(base + p.rva, &p.bytes, &new) } {
        Ok(()) => tracing::debug!("hook: the audio mix gives the stream lock back when it has no output stream"),
        Err(e) => tracing::warn!("hook: audio mix lock at title+{:#x} not patched: {e}", p.rva),
    }
}

/// Logs the active Windows default WASAPI render endpoint (`eMultimedia` vs
/// `eCommunications`) on a short-lived worker thread so silent GPU DisplayPort /
/// HDMI monitor endpoints are immediately visible in console and logs.
fn log_default_audio_output() {
    #[cfg(windows)]
    {
        let _ = std::thread::Builder::new()
            .name("kn-audio-probe".into())
            .spawn(probe_wasapi_default_endpoints)
            .and_then(|h| h.join().map_err(|_| std::io::Error::other("join")));
    }
}

#[cfg(windows)]
fn is_gpu_display_audio_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("amd high definition audio")
        || lower.contains("nvidia high definition audio")
        || lower.contains("intel(r) display audio")
        || lower.contains("hd audio driver for display audio")
}

#[cfg(windows)]
fn probe_wasapi_default_endpoints() {
    use std::ffi::c_void;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        d1: u32,
        d2: u16,
        d3: u16,
        d4: [u8; 8],
    }

    #[repr(C)]
    struct PropertyKey {
        fmtid: Guid,
        pid: u32,
    }

    #[repr(C)]
    struct PropVariant {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        ptr: *const u16,
        p2: usize,
    }

    const CLSID_MMDEVICE_ENUMERATOR: Guid = Guid {
        d1: 0xBCDE_0395,
        d2: 0xE52F,
        d3: 0x467C,
        d4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    const IID_IMMDEVICE_ENUMERATOR: Guid = Guid {
        d1: 0xA956_64D2,
        d2: 0x9614,
        d3: 0x4F35,
        d4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    const PKEY_DEVICE_FRIENDLY_NAME: PropertyKey = PropertyKey {
        fmtid: Guid {
            d1: 0xA45C_254E,
            d2: 0xDF1C,
            d3: 0x4EFD,
            d4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
        },
        pid: 14,
    };

    unsafe {
        let ole32_name: [u16; 10] = [
            b'o' as u16, b'l' as u16, b'e' as u16, b'3' as u16, b'2' as u16,
            b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
        ];
        let ole32 = LoadLibraryW(ole32_name.as_ptr());
        if ole32.is_null() {
            return;
        }
        let (Some(co_init), Some(co_create), Some(co_uninit), Some(pv_clear)) = (
            GetProcAddress(ole32, c"CoInitializeEx".as_ptr().cast()),
            GetProcAddress(ole32, c"CoCreateInstance".as_ptr().cast()),
            GetProcAddress(ole32, c"CoUninitialize".as_ptr().cast()),
            GetProcAddress(ole32, c"PropVariantClear".as_ptr().cast()),
        ) else {
            return;
        };

        let co_init: unsafe extern "system" fn(*const c_void, u32) -> i32 =
            std::mem::transmute(co_init);
        let co_create: unsafe extern "system" fn(
            *const Guid,
            *mut c_void,
            u32,
            *const Guid,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(co_create);
        let co_uninit: unsafe extern "system" fn() = std::mem::transmute(co_uninit);
        let pv_clear: unsafe extern "system" fn(*mut PropVariant) -> i32 =
            std::mem::transmute(pv_clear);

        let hr_init = co_init(std::ptr::null(), 0);
        let uninit = hr_init >= 0;

        let mut enumerator: *mut c_void = std::ptr::null_mut();
        if co_create(
            &CLSID_MMDEVICE_ENUMERATOR,
            std::ptr::null_mut(),
            23,
            &IID_IMMDEVICE_ENUMERATOR,
            &mut enumerator,
        ) == 0
            && !enumerator.is_null()
        {
            let release = |obj: *mut c_void| {
                let vtbl = *(obj as *const *const usize);
                let rel: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*vtbl.add(2));
                rel(obj);
            };
            let endpoint_name = |role: i32| -> Option<String> {
                let enum_vtbl = *(enumerator as *const *const usize);
                let get_default: unsafe extern "system" fn(
                    *mut c_void,
                    i32,
                    i32,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(*enum_vtbl.add(4));
                let mut dev: *mut c_void = std::ptr::null_mut();
                if get_default(enumerator, 0, role, &mut dev) != 0 || dev.is_null() {
                    return None;
                }
                let dev_vtbl = *(dev as *const *const usize);
                let open_props: unsafe extern "system" fn(
                    *mut c_void,
                    u32,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(*dev_vtbl.add(4));
                let mut store: *mut c_void = std::ptr::null_mut();
                let mut out = None;
                if open_props(dev, 0, &mut store) == 0 && !store.is_null() {
                    let store_vtbl = *(store as *const *const usize);
                    let get_val: unsafe extern "system" fn(
                        *mut c_void,
                        *const PropertyKey,
                        *mut PropVariant,
                    ) -> i32 = std::mem::transmute(*store_vtbl.add(5));
                    let mut pv = PropVariant {
                        vt: 0,
                        r1: 0,
                        r2: 0,
                        r3: 0,
                        ptr: std::ptr::null(),
                        p2: 0,
                    };
                    if get_val(store, &PKEY_DEVICE_FRIENDLY_NAME, &mut pv) == 0
                        && pv.vt == 31
                        && !pv.ptr.is_null()
                    {
                        let len = (0..512).take_while(|&i| *pv.ptr.add(i) != 0).count();
                        out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                            pv.ptr, len,
                        )));
                    }
                    let _ = pv_clear(&mut pv);
                    release(store);
                }
                release(dev);
                out
            };

            let playback = endpoint_name(1).or_else(|| endpoint_name(0));
            let comm = endpoint_name(2);
            release(enumerator);

            match (playback, comm) {
                (Some(play), Some(c)) if play != c && is_gpu_display_audio_name(&play) => {
                    tracing::warn!(
                        default_playback = %play,
                        default_communications = %c,
                        "audio: Windows default playback output is a GPU display audio endpoint while communications uses speakers/headset; if silent, switch Windows sound output to your speakers/headset"
                    );
                    println!("audio output   {play} (note: speakers/headset detected on '{c}')");
                }
                (Some(play), _) => {
                    tracing::info!(default_playback = %play, "audio: Windows default playback output");
                    println!("audio output   {play}");
                }
                (None, _) => {
                    tracing::warn!("audio: Windows reported no active default playback endpoint");
                }
            }
        }
        if uninit {
            co_uninit();
        }
    }
}

/// Computes the 2 MiB-aligned UI memory pool size for two 3840x2160 legacy UI
/// surfaces plus two `w x h` RGBA8 64 KiB-tiled (`SW_64KB_D_X`, 128x128 px/tile)
/// UI targets. The title asserts at `+0x247AF2D` that at most `0x1FFFFF` bytes
/// remain unused in this pool (Issues #7 & #14).
pub fn ui_pool_bytes_for(w: u32, h: u32) -> u32 {
    let surface_64k = |sw: u32, sh: u32| -> u64 {
        u64::from(sw.div_ceil(128)) * u64::from(sh.div_ceil(128)) * 65_536
    };
    let total = surface_64k(3840, 2160) * 2 + surface_64k(w, h) * 2;
    total.next_multiple_of(2 << 20) as u32
}

/// Patches the Series X (`+0x247AD4A`) and Series S (`+0x247AD45`) UI memory
/// pool sizes in the retail build when a custom output resolution is requested,
/// preventing the `+0x247AF2D` (`exit -2147483645`) assert at `System Init`.
pub fn ui_pool_for_resolution(blake3_hex: &str, base: usize, series_s: bool, (w, h): (u32, u32)) {
    const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
    const UI_POOL_X: usize = 0x0247_AD4A; // mov ecx, 0x04000000 (64 MiB)
    const UI_POOL_S: usize = 0x0247_AD45; // mov eax, 0x05200000 (82 MiB)
    if blake3_hex != RETAIL_BUILD {
        return;
    }
    // Stock Series X @ 3840x2160 (legacy flag 0) and Stock Series S @ 1920x1080 need no patch.
    if (!series_s && (w, h) == (3840, 2160)) || (series_s && (w, h) == (1920, 1080)) {
        return;
    }
    let pool = ui_pool_bytes_for(w, h);
    let bytes = pool.to_le_bytes();
    let (rva, expected, replacement) = if series_s {
        (
            UI_POOL_S,
            [0xB8, 0x00, 0x00, 0x20, 0x05],
            [0xB8, bytes[0], bytes[1], bytes[2], bytes[3]],
        )
    } else {
        (
            UI_POOL_X,
            [0xB9, 0x00, 0x00, 0x00, 0x04],
            [0xB9, bytes[0], bytes[1], bytes[2], bytes[3]],
        )
    };
    // SAFETY: verified retail build hash and exact stock opcode bytes before patching.
    match unsafe { kn_loader::patch(base + rva, &expected, &replacement) } {
        Ok(()) => {
            tracing::info!(
                width = w,
                height = h,
                pool_mb = pool >> 20,
                "hook: UI memory pool patched for custom resolution"
            );
            println!(
                "resolution     UI memory pool adjusted to {} MiB for {w}x{h}",
                pool >> 20
            );
        }
        Err(e) => {
            tracing::warn!("hook: UI pool at title+{rva:#x} not patched: {e}");
        }
    }
}

#[cfg(test)]
mod ui_pool_tests {
    use super::ui_pool_bytes_for;

    #[test]
    fn ui_pool_matches_known_console_and_1440p_sizes() {
        assert_eq!(ui_pool_bytes_for(1920, 1080), 0x0520_0000); // 82 MiB (exact Series S stock)
        assert_eq!(ui_pool_bytes_for(2560, 1440), 0x05E0_0000); // 94 MiB (exact Darner 1440p)
        assert_eq!(ui_pool_bytes_for(3840, 2160), 0x0800_0000); // 128 MiB (exact Darner 4K S)
        assert_eq!(ui_pool_bytes_for(1664, 936), 0x04E0_0000); // 78 MiB
        assert_eq!(ui_pool_bytes_for(1280, 720), 0x0480_0000); // 72 MiB
    }
}

#[cfg(test)]
mod alias_pool_tests {
    use super::ALIAS_PAGES;

    #[test]
    fn alias_pool_count_survives_the_titles_32_bit_shift() {
        // The page allocation does `mov ecx, count; shl ecx, 16` and then
        // asks for `(bytes + 0xFFFF) >> 16` pages: the count must come back.
        let bytes = ALIAS_PAGES
            .checked_mul(1 << 16)
            .expect("count fits the title's 32-bit bytes");
        assert_eq!((u64::from(bytes) + 0xFFFF) >> 16, u64::from(ALIAS_PAGES));
        // The most bytes of aliased resources at one step seen on Series X
        // at 3840x2160 with every quality option at ultra (#4585).
        assert!(u64::from(ALIAS_PAGES) << 16 >= 0x975D_0000);
    }
}

/// The write-combined heap's size given to the title in place of the
/// console's: the most its allocator's u32 offsets hold, on the heap's
/// 2 MiB pages.
const WC_HEAP: u64 = 0xF000_0000;
/// The alias pool's pages given to the title in place of the console's:
/// the most the title's count holds, since its page allocation turns the
/// count into bytes with a 32-bit `shl 16` (4 GiB less one page). The
/// pages are a reserved section never committed (`kn_hle`
/// `alias_pool_pages`), so the count costs addresses, not memory. 2 GiB
/// was not enough for Series X at 3840x2160 with every quality option at
/// ultra: the placer (`+0x2473E20`) wanted 0x975D0000 bytes and broke at
/// `+0x2473E88` on every start (#4585).
const ALIAS_PAGES: u32 = 0xFFFF;

/// `xmem_extheap_alloc_vfn` and `xmem_extheap_free_vfn` as they were.
static WC_HEAP_ALLOC: AtomicUsize = AtomicUsize::new(0);
static WC_HEAP_FREE: AtomicUsize = AtomicUsize::new(0);

/// In place of `xmem_extheap_alloc_vfn(allocator, size, align)`: the
/// function as it was, then the pages of what it handed out are committed
/// if the allocator is the write-combined heap's (`kn_gpu::wcdemand`).
extern "system" fn wc_heap_alloc(allocator: u64, size: u64, align: u64) -> u64 {
    // SAFETY: the function as it was, with its arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_ALLOC.load(Ordering::Acquire)) };
    let at = original(allocator, size, align);
    kn_hle::wcdemand::allocated(allocator as usize, at as usize, size as usize);
    at
}

/// In place of `xmem_extheap_free_vfn(allocator, address)`: the pages only
/// this allocation holds are given back, then the function as it was.
extern "system" fn wc_heap_free(allocator: u64, at: u64) -> u64 {
    kn_hle::wcdemand::freeing(allocator as usize, at as usize);
    // SAFETY: the function as it was, with its arguments; its `rax` is passed back.
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_FREE.load(Ordering::Acquire)) };
    original(allocator, at)
}

/// Gives the title's write-combined heap and its alias pool room past the
/// console's (`kn_game::hooks::Capacities`), in the image at `base`,
/// if it is a build we have them for. Both are sized for the console's
/// memory, by the model the title sees, and the title stops at a break
/// when its render targets do not fit: at the render sizes and quality
/// options this host is given they do not (the pool's placer wanted 811
/// and 1293 MiB of its 710; the heap had no range for a target of the
/// output's size). Here neither size is memory: the heap is a reservation
/// committed as the title allocates from it (`kn_gpu::wcdemand`), and
/// the pool's pages are a section never committed, its targets and buffers
/// on the card only (`kn_gpu::regions`).
///
/// The pool's page numbers lie in a table in the image with room for 1 GiB
/// of pages, so the table moves to memory of ours near the image and the
/// four instructions that address it are aimed there; without that the
/// pool keeps the console's size. Call before the title runs.
/// `slot_ensure` as it was, and the title's lock functions and the range
/// allocator's lock token, as addresses (`kn_game::hooks::RangeAllocator`).
static SLOT_ENSURE: AtomicUsize = AtomicUsize::new(0);
static RANGE_LOCK: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// In place of `slot_ensure(owner, size, slot)`: the function, with the range
/// allocator's lock held from its unlocked size check to its last allocation, so
/// two workers cannot both allocate a slot's live node. The lock is the title's
/// own and recursive: the frees and allocations inside take it again as they did.
extern "system" fn slot_ensuring(owner: u64, size: u64, slot: u64) -> u64 {
    let [lock_fn, unlock_fn, lock] = [0, 1, 2].map(|i| RANGE_LOCK[i].load(Ordering::Acquire));
    // SAFETY: the title's function as it was and its lock functions, whose
    // addresses were stored before the detour was placed; the registers reach
    // the function as its caller set them.
    unsafe {
        let original: extern "system" fn(u64, u64, u64) -> u64 = std::mem::transmute(SLOT_ENSURE.load(Ordering::Acquire));
        let enter: extern "system" fn(usize) = std::mem::transmute(lock_fn);
        let leave: extern "system" fn(usize) = std::mem::transmute(unlock_fn);
        enter(lock);
        let result = original(owner, size, slot);
        leave(lock);
        result
    }
}

type EntityColumnLookupFn = extern "system" fn(usize, u32) -> *const u8;

static ENTITY_COLUMN_ORIG: AtomicUsize = AtomicUsize::new(0);
static ENTITY_COLUMN_LOOKUPS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static ENTITY_COLUMN_OFFSETS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static ENTITY_COLUMN_INSTALLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static ENTITY_COLUMN_NULL_RESCUES: AtomicU64 = AtomicU64::new(0);

#[inline]
fn eval_entity_column_flag(
    this: usize,
    rdx: u64,
    lookups: [EntityColumnLookupFn; 3],
    offsets: [usize; 3],
) -> (u32, bool) {
    if this == 0 {
        return (0, true);
    }
    let col = u32::from(rdx as u16);
    for (lookup, offset) in lookups.into_iter().zip(offsets) {
        let ptr = lookup(this, col);
        if !ptr.is_null() {
            // SAFETY: non-null entity component column record returned by the title's lookup.
            return (u32::from(unsafe { *ptr.add(offset) }), false);
        }
    }
    (0, true)
}

extern "system" fn entity_column_flag_detour(this: usize, rdx: u64) -> u32 {
    let lookups = [0, 1, 2].map(|i| {
        let addr = ENTITY_COLUMN_LOOKUPS[i].load(Ordering::Acquire);
        // SAFETY: verified title helper addresses stored before placing the detour.
        unsafe { std::mem::transmute::<usize, EntityColumnLookupFn>(addr) }
    });
    let offsets = [0, 1, 2].map(|i| ENTITY_COLUMN_OFFSETS[i].load(Ordering::Relaxed));
    let (val, all_null) = eval_entity_column_flag(this, rdx, lookups, offsets);
    if all_null {
        let n = ENTITY_COLUMN_NULL_RESCUES.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 {
            tracing::warn!(
                this = format_args!("{this:#x}"),
                col = u32::from(rdx as u16),
                "hook: rescued null entity component column lookup at title+0x56edab"
            );
        }
    }
    val
}

fn verify_entity_column_guard_bytes(
    image_bytes: &[u8],
    g: &kn_game::hooks::EntityColumnGuard,
) -> bool {
    image_bytes.len() == g.full_bytes.len() && image_bytes == g.full_bytes
}

/// Detours `+0x56ed70` after verifying its exact 72-byte body (`0x56ed70..0x56edb8`)
/// so a null third component lookup returns `0` cleanly instead of crashing on
/// `[0 + 0xe]` at `+0x56edab` after idling on the main menu (Issue #3).
pub fn entity_column_null_guard(blake3_hex: &str, base: usize) {
    let Some(g) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.entity_column_guard.as_ref())
    else {
        return;
    };
    if ENTITY_COLUMN_INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    // SAFETY: `base` is the mapped title image for `blake3_hex`; verify all 72 bytes
    // of `+0x56ed70..+0x56edb8` before writing anything.
    let got = unsafe {
        std::slice::from_raw_parts((base + g.func.rva) as *const u8, g.full_bytes.len())
    };
    if !verify_entity_column_guard_bytes(got, g) {
        ENTITY_COLUMN_INSTALLED.store(false, Ordering::Release);
        tracing::warn!(
            rva = format_args!("{:#x}", g.func.rva),
            "hook: entity column null guard skipped (72-byte signature mismatch)"
        );
        return;
    }
    for (i, (&lookup_rva, &field_off)) in g.lookups.iter().zip(&g.field_offsets).enumerate() {
        ENTITY_COLUMN_LOOKUPS[i].store(base + lookup_rva, Ordering::Release);
        ENTITY_COLUMN_OFFSETS[i].store(field_off, Ordering::Relaxed);
    }
    let f = g.func;
    // SAFETY: full 72-byte function body verified above; no title code runs yet.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            entity_column_flag_detour as *const () as usize,
            &ENTITY_COLUMN_ORIG,
        )
    } {
        Ok(()) => tracing::info!(
            "hook: null-safe entity column lookup installed at title+{:#x}",
            f.rva
        ),
        Err(e) => {
            ENTITY_COLUMN_INSTALLED.store(false, Ordering::Release);
            tracing::warn!(
                "hook: entity column null guard at title+{:#x} not placed: {e}",
                f.rva
            );
        }
    }
}

#[cfg(test)]
mod entity_column_guard_tests {
    use super::{eval_entity_column_flag, verify_entity_column_guard_bytes};

    const RETAIL_BUILD: &str =
        "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

    static RECORD_A: [u8; 24] = {
        let mut r = [0u8; 24];
        r[0x10] = 0xA1;
        r
    };
    static RECORD_B: [u8; 24] = {
        let mut r = [0u8; 24];
        r[0x05] = 0xB2;
        r
    };
    static RECORD_C: [u8; 24] = {
        let mut r = [0u8; 24];
        r[0x0E] = 1;
        r
    };

    extern "system" fn null_lookup(_this: usize, _col: u32) -> *const u8 {
        std::ptr::null()
    }
    extern "system" fn hit_a(_this: usize, col: u32) -> *const u8 {
        if col == 0x1234 {
            RECORD_A.as_ptr()
        } else {
            std::ptr::null()
        }
    }
    extern "system" fn hit_b(_this: usize, col: u32) -> *const u8 {
        if col == 0x2345 {
            RECORD_B.as_ptr()
        } else {
            std::ptr::null()
        }
    }
    extern "system" fn hit_c(_this: usize, col: u32) -> *const u8 {
        if col == 0x3456 {
            RECORD_C.as_ptr()
        } else {
            std::ptr::null()
        }
    }

    #[test]
    fn entity_column_guard_verifies_72_bytes_and_handles_all_three_columns_and_null_tail() {
        let g = kn_game::hooks::hooks(RETAIL_BUILD)
            .and_then(|h| h.entity_column_guard)
            .expect("1.0.2.1 entity_column_guard");
        assert!(verify_entity_column_guard_bytes(g.full_bytes, &g));
        let mut tampered = *g.full_bytes;
        tampered[59] ^= 0xFF; // tamper `mov al, [rax+0Eh]` at +0x56edab
        assert!(!verify_entity_column_guard_bytes(&tampered, &g));

        let lookups = [hit_a, hit_b, hit_c];
        let offsets = g.field_offsets;

        // Column 0 hit (`[rax+0x10]`), with garbage in high bits of `rdx` masked via `movzx esi, dx`.
        assert_eq!(
            eval_entity_column_flag(0x1000, 0xDEAD_BEEF_FFFF_1234, lookups, offsets),
            (0xA1, false)
        );
        // Column 1 hit (`[rax+0x05]`).
        assert_eq!(
            eval_entity_column_flag(0x1000, 0x2345, lookups, offsets),
            (0xB2, false)
        );
        // Column 2 hit (`[rax+0x0E]`).
        assert_eq!(
            eval_entity_column_flag(0x1000, 0x3456, lookups, offsets),
            (1, false)
        );
        // All three lookups return null (previously crashed reading `[0 + 0x0E]` at `+0x56edab`): returns `(0, true)`.
        assert_eq!(
            eval_entity_column_flag(0x1000, 0x9999, lookups, offsets),
            (0, true)
        );
        assert_eq!(
            eval_entity_column_flag(
                0x1000,
                0,
                [null_lookup, null_lookup, null_lookup],
                offsets,
            ),
            (0, true)
        );
        // Null `this` pointer also safely returns `(0, true)`.
        assert_eq!(
            eval_entity_column_flag(0, 0x1234, lookups, offsets),
            (0, true)
        );
    }
}

/// Detours the title's `slot_ensure` in the image at `base` to run under its
/// range allocator's lock, if it is a build we have the offsets for
/// (`kn_game::hooks::RangeAllocator`). Without it two workers can link one
/// node twice, and the title hangs minutes to hours into play at a busy place
/// and ends at its watchdog. Call before the title runs.
pub fn range_allocator(blake3_hex: &str, base: usize) {
    entity_column_null_guard(blake3_hex, base);
    let Some(r) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.range_allocator) else {
        tracing::warn!("hook: none for this build (range allocator): its race can hang the title");
        return;
    };
    for (i, rva) in [r.lock_fn, r.unlock_fn, r.lock].into_iter().enumerate() {
        RANGE_LOCK[i].store(base + rva, Ordering::Release);
    }
    let f = r.slot_ensure;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`;
    // `detour` compares the entry's bytes; no title code runs yet.
    match unsafe {
        kn_loader::detour(base + f.rva, f.entry, f.rip_relative, slot_ensuring as *const () as usize, &SLOT_ENSURE)
    } {
        Ok(()) => tracing::info!("hook: range allocator's slot_ensure at title+{:#x} runs under its lock", f.rva),
        Err(e) => tracing::warn!("hook: range allocator's slot_ensure at title+{:#x} not placed: {e}; its race can hang the title", f.rva),
    }
}

pub fn capacities(blake3_hex: &str, base: usize) {
    let Some(c) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.capacities.as_ref()) else {
        tracing::warn!("hook: none for this build (capacities): the write-combined heap and the alias pool are the console's");
        return;
    };
    kn_hle::title_wc_heap(base + c.wc_heap_allocator);
    // The heap committed as it is used: both entries hooked, or the heap
    // stays the title's own commit (at the size patched below).
    let entries = [
        ("xmem_extheap_alloc_vfn", c.wc_heap_alloc, wc_heap_alloc as *const () as usize, &WC_HEAP_ALLOC),
        ("xmem_extheap_free_vfn", c.wc_heap_free, wc_heap_free as *const () as usize, &WC_HEAP_FREE),
    ];
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = entries
        .iter()
        .find(|(_, f, ..)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    match differs {
        Some((name, f, ..)) => tracing::warn!("hook: {name} at title+{:#x} is not the code the table names", f.rva),
        None => {
            // SAFETY: the table is for this exact image (its hash), mapped at `base`, its
            // entries compared above, and no title code runs yet. The alloc's detour goes
            // first: alone it commits pages that are committed already.
            let placed = entries.iter().all(|&(name, f, hook, original)| {
                match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                        false
                    }
                }
            });
            if placed {
                kn_hle::wcdemand::arm(base + c.wc_heap_allocator);
                tracing::debug!("hook: write-combined heap reserved, committed as the title allocates from it");
            }
        }
    }
    // SAFETY (every patch below): the table is for this exact image (its
    // hash), mapped at `base`; each patch replaces bytes it compares
    // first with as many, and no title code runs yet.
    let heap = c
        .wc_heap
        .iter()
        .filter(|&&(rva, size)| match unsafe {
            kn_loader::patch(base + rva, &size.to_le_bytes(), &WC_HEAP.to_le_bytes())
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("hook: write-combined heap size at title+{rva:#x} not patched: {e}");
                false
            }
        })
        .count();
    tracing::debug!(
        "hook: write-combined heap of {WC_HEAP:#x} bytes in {heap} of {} rows of the title's sizes",
        c.wc_heap.len()
    );

    let table = match kn_loader::near_data(base + c.alias_page_table, ALIAS_PAGES as usize * 8) {
        Ok(table) => table,
        Err(e) => {
            tracing::warn!("hook: alias pool not enlarged: {e}");
            return;
        }
    };
    // An instruction that addresses the table, aimed at `to`.
    let lea = |rva: usize, head: [u8; 3], to: usize| -> Option<[u8; 7]> {
        let disp = i32::try_from(to as i64 - (base + rva + 7) as i64).ok()?;
        let mut code = [0u8; 7];
        code[..3].copy_from_slice(&head);
        code[3..].copy_from_slice(&disp.to_le_bytes());
        Some(code)
    };
    let image = base + c.alias_page_table;
    let mut moved = 0;
    for &(rva, head) in &c.alias_page_table_uses {
        let done = match (lea(rva, head, image), lea(rva, head, table)) {
            (Some(old), Some(new)) => unsafe { kn_loader::patch(base + rva, &old, &new) }.map_err(|e| e.to_string()),
            _ => Err("the table of ours is out of reach".to_owned()),
        };
        if let Err(e) = done {
            tracing::warn!("hook: alias pool not enlarged: its page table's use at title+{rva:#x}: {e}");
            break;
        }
        moved += 1;
    }
    if moved < c.alias_page_table_uses.len() {
        // All four or none: the page allocation fills the table the placer reads.
        for &(rva, head) in &c.alias_page_table_uses[..moved] {
            if let (Some(old), Some(new)) = (lea(rva, head, image), lea(rva, head, table)) {
                // SAFETY: as above; the bytes written a moment ago.
                let _ = unsafe { kn_loader::patch(base + rva, &new, &old) };
            }
        }
        return;
    }
    let pages = c
        .alias_pages
        .iter()
        .filter(|&&(rva, opcode, count)| {
            let code = |n: u32| {
                let mut code = [opcode; 5];
                code[1..].copy_from_slice(&n.to_le_bytes());
                code
            };
            match unsafe { kn_loader::patch(base + rva, &code(count), &code(ALIAS_PAGES)) } {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("hook: alias pool page count at title+{rva:#x} not patched: {e}");
                    false
                }
            }
        })
        .count();
    if pages > 0 {
        kn_hle::alias_pool_pages(ALIAS_PAGES as usize);
    }
    tracing::debug!(
        "hook: alias pool of {ALIAS_PAGES:#x} pages ({} MiB) in {pages} of {} console models' counts, its page table moved to {table:#x}",
        ALIAS_PAGES as usize >> 4,
        c.alias_pages.len()
    );
}

/// The title's functions as they were, for the detours below, and where
/// its globals for the pager's windows are.
static RELEASE: AtomicUsize = AtomicUsize::new(0);
static RELEASE_MAP: AtomicUsize = AtomicUsize::new(0);
static VERTEX_FILLS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static WINDOW_GLOBALS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// The pager's windows as the title's globals hold them now.
fn pager_windows() -> kn_hle::streamed::Windows {
    // SAFETY: the title's globals, eight bytes each, in its mapped image
    // (their addresses were stored before any detour could run).
    let read = |i: usize| unsafe { (WINDOW_GLOBALS[i].load(Ordering::Relaxed) as *const usize).read_volatile() };
    kn_hle::streamed::Windows { cpu: read(0), size: read(1), gpu: read(2) }
}

/// The physical chunks of a resource map as the title lays it out: counts
/// of virtual and physical chunks at +0 and +1, chunks of 24 bytes
/// `{source, destination, size}` from +16, the physical ones after the
/// virtual ones; (destination, size) of each.
///
/// # Safety
/// `map` is a resource map the title passed to one of its functions, alive
/// for the call.
unsafe fn physical_chunks(map: *const u8) -> Vec<(usize, usize)> {
    // SAFETY: by the contract, the header and the chunks it counts.
    unsafe {
        let (virtuals, physicals) = (usize::from(map.read()), usize::from(map.add(1).read()));
        (virtuals..virtuals + physicals)
            .map(|i| {
                let chunk = map.add(16 + 24 * i).cast::<u64>();
                (chunk.add(1).read_unaligned() as usize, chunk.add(2).read_unaligned() as usize)
            })
            .collect()
    }
}

/// In place of `xmem_pager_writeback_ranges_if_unaliased_q(map)`, with the
/// layer's allocator in the pager's place (`kn_gpu::pager`): the map's
/// physical chunks are final. The title's function does nothing else on a
/// console with a GPU, and with the pager's windows one it writes the
/// chunks' cache lines back, which is the console's concern and not the
/// host's. It has no result (what it leaves in the register is the window's
/// address or its loop's counter).
extern "system" fn chunks_placed(map: *const u8) {
    // SAFETY: the map the title passed, alive for this call.
    let chunks = unsafe { physical_chunks(map) };
    kn_hle::streamed::placed(pager_windows(), &chunks);
}

/// In place of `xmem_stream_free_single_chunk_q(address, size,
/// is_physical)`: a physical chunk stops being final, then the function
/// gives it back (from then on it can be handed out again).
extern "system" fn chunk_released(address: u64, size: u64, is_physical: u64) -> u64 {
    // SAFETY: as above, three arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(RELEASE.load(Ordering::Acquire)) };
    // A byte, in the low byte of its register.
    if is_physical & 0xff != 0 {
        kn_hle::streamed::released(
            pager_windows(),
            address as usize,
            size as usize,
            kn_hle::streamed::Release::Chunk,
        );
    }
    original(address, size, is_physical)
}

/// In place of `xmem_resource_map_release_q(manager, map)`: the map's
/// physical chunks that go back other than through
/// `xmem_stream_free_single_chunk_q` (under 0x801 bytes, to the tiny slab;
/// all of a map with a page count at +2) stop being final, then the
/// function releases the map.
extern "system" fn map_released(manager: usize, map: *const u8) -> u64 {
    // SAFETY: as above, two arguments.
    let original: extern "system" fn(usize, *const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_MAP.load(Ordering::Acquire)) };
    // SAFETY: the map the title passed, alive for this call.
    let (whole, chunks) = unsafe { (map.add(2).cast::<u16>().read_unaligned() != 0, physical_chunks(map)) };
    let windows = pager_windows();
    for (address, size) in chunks {
        if address != 0 && (whole || size < 0x801) {
            kn_hle::streamed::released(windows, address, size, kn_hle::streamed::Release::InMap);
        }
    }
    original(manager, map)
}

/// In place of one of the three functions that write the vertices of a
/// vertex-buffer editor copy (`fn(owner, ...)`): the function itself, then
/// the bytes of the vertex buffer of the copy the owner now shows are final
/// (`kn_gpu::streamed::filled`). The buffer has no resource of the API
/// (bind 9: `gbuf_wants_d3d_resource` is false), so its range is read from
/// the title's buffer object.
fn vertex_copy_filled<const N: usize>(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; it takes at most four integer
    // arguments and its `rax` is passed back as it comes.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(VERTEX_FILLS[N].load(Ordering::Acquire)) };
    let result = original(owner, b, c, d);
    // SAFETY: the owner the title passed, alive for this call: its current
    // copy at +32 (null if none was made), the copy's vertex buffer object
    // at +32 (null if its creation failed), which the copy keeps alive.
    let (memory, len) = unsafe {
        let copy = (owner as *const u8).add(32).cast::<usize>().read_unaligned();
        let buffer = if copy == 0 { 0 } else { (copy as *const u8).add(32).cast::<usize>().read_unaligned() };
        if buffer == 0 {
            (0, 0)
        } else {
            let buffer = resource_at(buffer as *const u8);
            (buffer.memory, buffer.len)
        }
    };
    kn_hle::streamed::filled(pager_windows(), memory, len);
    result
}

extern "system" fn vertex_copy_filled_0(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<0>(owner, b, c, d)
}

extern "system" fn vertex_copy_filled_1(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<1>(owner, b, c, d)
}

extern "system" fn vertex_copy_filled_2(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<2>(owner, b, c, d)
}

/// Detours the streaming pager's placement and releases of chunks in the
/// image at `base`, if it is a build we have them for: what they say makes
/// physical chunks final for the host copies (`kn_gpu::streamed`).
/// Call before the title runs.
pub fn streamed_final(blake3_hex: &str, base: usize) {
    let Some(chunks) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.streamed) else {
        tracing::warn!("hook: none for this build (streamed chunks): no streamed chunk is final");
        return;
    };
    for (slot, rva) in WINDOW_GLOBALS.iter().zip([chunks.window_a, chunks.window_size, chunks.window_b]) {
        slot.store(base + rva, Ordering::Relaxed);
    }
    // The vertex copies' fills: without them a vertex copy's piece keeps
    // the bytes it had when it was made (`kn_gpu::pieces::filled`).
    let fills = [
        ("gbuf_vertex_copy_fill_q", vertex_copy_filled_0 as *const () as usize),
        ("gbuf_vertex_copy_fill_from_editor_q", vertex_copy_filled_1 as *const () as usize),
        ("gbuf_vertex_copy_fill_b_q", vertex_copy_filled_2 as *const () as usize),
    ];
    for (((name, hook), f), original) in fills.into_iter().zip(&chunks.vertex_copy_fills).zip(&VERTEX_FILLS) {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => tracing::warn!(
                "hook: {name} at title+{:#x} not placed: {e}; vertex copies it fills keep the bytes \
                 they were made with (streamed chunks)",
                f.rva
            ),
        }
    }
    // The releases first: a placement detoured without them would leave
    // ranges final after their release.
    let detours = [
        ("xmem_stream_free_single_chunk_q", &chunks.release, chunk_released as *const () as usize, &RELEASE),
        ("xmem_resource_map_release_q", &chunks.release_map, map_released as *const () as usize, &RELEASE_MAP),
    ];
    for (name, f, hook, original) in detours {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; no streamed chunk is final \
                     (streamed chunks)",
                    f.rva
                );
                return;
            }
        }
    }
    let f = &chunks.place;
    // SAFETY: as above; the function is replaced for good (its entry is
    // compared first).
    match unsafe { kn_loader::replace(base + f.rva, f.entry, chunks_placed as *const () as usize) } {
        Ok(()) => tracing::debug!(
            "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} replaced (streamed chunks)",
            f.rva
        ),
        Err(e) => {
            tracing::warn!(
                "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} not replaced: {e}; no \
                 streamed chunk is final (streamed chunks)",
                f.rva
            );
            return;
        }
    }
}

/// Where the title keeps what the replacements of its pager read: the
/// windows' bases and size, the prereserved window and its size (offsets
/// resolved to addresses), and the functions the readback's destination
/// calls.
static PAGER_GLOBALS: std::sync::OnceLock<PagerGlobals> = std::sync::OnceLock::new();

struct PagerGlobals {
    window_a: usize,
    window_size: usize,
    window_b: usize,
    prereserved: usize,
    prereserved_size: usize,
    readback: kn_game::hooks::ReadbackCalls,
    base: usize,
}

fn pager_globals() -> &'static PagerGlobals {
    PAGER_GLOBALS.get().expect("set before the replacements are placed")
}

/// In place of `xmem_pager_init(window_size, pool_size)`: the arena of the
/// layer's allocator, of the window's size (the prereserved window's, which
/// overrides the argument as in the title's code), in the title's window's
/// address range (XMem flags 0x21: from 4 GiB to 2^40), published as both
/// windows; no pool, no pool view, no queue. Beside it, by the same call,
/// the range of the pieces' addresses (`kn_gpu::pieces`), of the
/// same size: reserved, never backed. 0 if the windows are set already, or
/// the arena cannot be reserved (said).
extern "system" fn pager_init(window_size: u64, _pool_size: u64) -> u64 {
    let g = pager_globals();
    // SAFETY: the title's globals, eight bytes each, in its mapped image.
    let read = |at: usize| unsafe { (at as *const u64).read_volatile() };
    if read(g.window_a) != 0 {
        return 0;
    }
    let (pre, pre_size) = (read(g.prereserved), read(g.prereserved_size));
    let size = if pre != 0 && pre_size != 0 { pre_size } else { window_size } as usize;
    const MEM_RESERVE: u32 = 0x2000;
    const PAGE_READWRITE: u32 = 4;
    let arena =
        kn_hle::modules::xmem::XMemVirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, 0x21, PAGE_READWRITE);
    if arena.is_null() {
        kn_hle::pager::not_reserved(size);
        return 0;
    }
    kn_hle::pager::open(arena as usize, size);
    let pieces =
        kn_hle::modules::xmem::XMemVirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, 0x21, PAGE_READWRITE);
    if pieces.is_null() {
        kn_hle::pieces::not_reserved(size);
    } else {
        kn_hle::pieces::open(pieces as usize, size);
    }
    // SAFETY: the title's globals, as above; no title thread reads them
    // before the init returns.
    unsafe {
        (g.window_size as *mut u64).write_volatile(size as u64);
        (g.window_b as *mut u64).write_volatile(arena as u64);
        (g.window_a as *mut u64).write_volatile(arena as u64);
    }
    1
}

/// In place of `xmem_pager_alloc_resource_map(cmds, map)`.
extern "system" fn pager_alloc_map(_cmds: usize, map: *mut u8) -> u64 {
    // SAFETY: the title's resource map, alive for the call.
    u64::from(unsafe { kn_hle::pager::alloc_map(map) })
}

/// In place of `xmem_pager_free_resource_map(cmds, map)`.
extern "system" fn pager_free_map(_cmds: usize, map: *mut u8) {
    // SAFETY: as above.
    unsafe { kn_hle::pager::free_map(map) }
}

/// In place of `xmem_pager_span_encode(address, size)`: no span of pool
/// pages, so every read names its destination by address.
extern "system" fn pager_span_encode(_address: u64, _size: u64) -> u64 {
    0
}

/// In place of `xmem_readback_item_alloc_dest_q(item)` (0x1409799E0, read
/// in its disassembly): it sizes the item and says where the CPU reads the
/// texture, as the title's does with three differences. The copy into a
/// block of the general heap is made whenever `tex_readback_copy_wanted_q`
/// says so (the title's test that window A is not window B is gone: the
/// card's memory is apart from the processor's here, always); the
/// texture's address is taken as it is (the title moves one in window B
/// into window A; the allocator's arena is both windows); and an item over
/// a texture the card writes reads a block of the layer's (below).
///
/// The item (`rage_tex_readback_item`): +8 its descriptor (width +8, height
/// +0xA, depth +0xC, dimension +0xE, format +0xF), +0x18 the CPU's source,
/// +0x24 the size, +0x30 the texture, +0x38 the getter, +0x40 the mip
/// (eight bytes copied), +0x48 the kind, +0x50 the copy's destination,
/// +0x58 the row pitch. The texture (`rage_gpu_resource`): +8 the count,
/// +0xC the stride (low 12 bits), +0xE the bind flags, +0x10 the memory
/// flags, +0x18 the memory, +0x20 the resource, +0x30 the attribute list,
/// +0x38 its descriptor, whose byte +0xC (+0x44) holds the flags.
extern "system" fn readback_dest(item: *mut u8) -> u64 {
    let g = pager_globals();
    let calls = &g.readback;
    let at = |rva: usize| g.base + rva;
    // SAFETY: the title's functions at their offsets in this build, with
    // the signatures read in their disassembly.
    let (substitute, blocks, bits, getter, set_getter, copy_wanted, new16, plain_size) = unsafe {
        (
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.substitute)),
            std::mem::transmute::<usize, extern "system" fn(u32, u32, u32) -> u32>(at(calls.blocks)),
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.bits)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> usize>(at(calls.getter)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8, usize)>(at(calls.set_getter)),
            std::mem::transmute::<usize, extern "system" fn(usize, u8) -> u64>(at(calls.copy_wanted)),
            std::mem::transmute::<usize, extern "system" fn(u64) -> u64>(at(calls.new16)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> u32>(at(calls.plain_size)),
        )
    };
    // SAFETY: the item the title passed and its texture, alive for the call,
    // at the offsets above.
    unsafe {
        let mut format = u32::from(item.add(0xF).read());
        if (format <= 0x37 && (0x0080_0100_0010_0000u64 >> format) & 1 != 0) || format == 0x76 {
            format = substitute(format);
            item.add(0xF).write(format as u8);
        }
        let texture = item.add(0x30).cast::<*mut u8>().read_unaligned();
        // Block-compressed formats (BC1 to BC5, BC6H and BC7, and 121 to 124):
        // a row of blocks is four rows of pixels.
        let bc = (format.wrapping_sub(0x46) as u8) < 0xF
            || (format.wrapping_sub(0x5E) as u8) < 6
            || (format.wrapping_sub(0x79) as u8) < 4;
        let shift = u32::from(bc) * 2;
        let width = blocks(u32::from(item.add(8).cast::<u16>().read_unaligned()), format, 0);
        let height = blocks(u32::from(item.add(0xA).cast::<u16>().read_unaligned()), format, 0);
        // Bits times width, in bytes (per row of blocks for a compressed
        // format), on 256 bytes, at least 256.
        let row = (bits(format).wrapping_mul(width) >> ((shift ^ 3) & 31)).wrapping_add(0xFF) & 0xFFFF_FF00;
        let pitch = if row >= 0x101 { row } else { 0x100 };
        item.add(0x58).cast::<u32>().write_unaligned(pitch);
        let depth =
            if item.add(0xE).read() == 3 { u32::from(item.add(0xC).cast::<u16>().read_unaligned()) } else { 1 };
        item.add(0x24).cast::<u32>().write_unaligned(depth.wrapping_mul(height).wrapping_mul(pitch >> shift));
        item.add(0x50).cast::<u64>().write_unaligned(0);
        // A texture the card writes: the console's reader read its memory
        // in place, through a layout of the texture's. Here the item reads
        // a block of the layer's holding the item's level, rows in order at
        // the item's pitch (`crate::copyback::item_block`), through the
        // layout of the item's description (its level the first) in the
        // plain layout: swizzle mode (byte 8) 0 and flags byte 0xC without
        // 0x10, which would force a tiled mode (`tex_desc_to_d3d_desc`).
        let resource = texture.add(0x20).cast::<usize>().read_unaligned();
        if crate::copyback::card_written(resource) {
            let mut block = [0u64; 4];
            let b = block.as_mut_ptr().cast::<u8>();
            std::ptr::copy_nonoverlapping(item.add(8).cast_const(), b, 14);
            b.add(8).write(0);
            b.add(0xC).write(b.add(0xC).read() & !0x10);
            b.add(0xE).write(texture.add(0x10).read() & 3);
            b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
            b.add(0x1C).write(item.add(0x48).read());
            let layout = getter(b);
            set_getter(item, layout);
            return crate::copyback::item_block(item as usize, resource, layout);
        }
        // The getter's block: the texture's descriptor (its first 14
        // bytes), the memory flags' low two bits, the item's mip (eight
        // bytes), the bind flags, the kind. The title leaves byte 15 and
        // the last three as its stack held them; here they are 0.
        let mut block = [0u64; 4];
        let b = block.as_mut_ptr().cast::<u8>();
        b.cast::<u64>().write_unaligned(texture.add(0x38).cast::<u64>().read_unaligned());
        b.add(6).cast::<u64>().write_unaligned(texture.add(0x3E).cast::<u64>().read_unaligned());
        b.add(0xE).write(texture.add(0x10).read() & 3);
        b.add(0x10).cast::<u64>().write_unaligned(item.add(0x40).cast::<u64>().read_unaligned());
        b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
        b.add(0x1C).write(item.add(0x48).read());
        set_getter(item, getter(b));
        let mut memory = texture.add(0x18).cast::<u64>().read_unaligned();
        if memory == 0 {
            // The resource's GPU address (its vtable's +88).
            let resource = texture.add(0x20).cast::<*mut usize>().read_unaligned();
            let vtable = resource.read() as *const usize;
            let gpu_address: extern "system" fn(*mut usize) -> u64 = std::mem::transmute(vtable.add(11).read());
            memory = gpu_address(resource);
        }
        let bytes = u32::from(texture.add(0xC).cast::<u16>().read_unaligned() & 0xFFF)
            .wrapping_mul(texture.add(8).cast::<u32>().read_unaligned());
        if copy_wanted(texture.add(0x30).cast::<usize>().read_unaligned(), texture.add(0x44).read()) != 0 {
            memory = new16(u64::from(bytes));
            item.add(0x50).cast::<u64>().write_unaligned(memory);
        }
        item.add(0x18).cast::<u64>().write_unaligned(memory);
        let size = if bytes != 0 { bytes } else { plain_size(item.add(8)) };
        item.add(0x24).cast::<u32>().write_unaligned(size);
        u64::from(size)
    }
}

/// Replaces the streaming pager's entry points in the image at `base` with
/// the layer's allocator (`kn_gpu::pager`). All or none: every entry
/// is compared before the first is written. The layer serves streamed
/// memory only through the allocator, so a build with no table, or an
/// image whose entries are not the code the table names, is an error that
/// stops the run. Call before the title runs, and before
/// [`streamed_final`], which follows it.
/// `budget`: the pool budget the launch asked for in the title's place, in
/// bytes (`kn_gpu::pager`, `lower_budget`).
pub fn stream_pager(blake3_hex: &str, base: usize, budget: Option<u64>) -> Result<(), String> {
    let Some(p) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.stream_pager) else {
        return Err("no table of the streaming pager's entry points for this build (stream pager): the layer serves \
                    streamed memory only through its allocator in the pager's place"
            .into());
    };
    let replacements = [
        ("xmem_pager_init", p.init, pager_init as *const () as usize),
        ("xmem_pager_alloc_resource_map", p.alloc_map, pager_alloc_map as *const () as usize),
        ("xmem_pager_free_resource_map", p.free_map, pager_free_map as *const () as usize),
        ("xmem_pager_span_encode", p.span_encode, pager_span_encode as *const () as usize),
        ("xmem_readback_item_alloc_dest_q", p.readback_dest, readback_dest as *const () as usize),
    ];
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = replacements
        .iter()
        .find(|(_, f, _)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f, _)) = differs {
        return Err(format!(
            "{name} at title+{:#x} is not the code the table names (stream pager): the layer serves streamed memory \
             only through its allocator in the pager's place",
            f.rva
        ));
    }
    let _ = PAGER_GLOBALS.set(PagerGlobals {
        window_a: base + p.window_a,
        window_size: base + p.window_size,
        window_b: base + p.window_b,
        prereserved: base + p.prereserved,
        prereserved_size: base + p.prereserved_size,
        readback: p.readback_calls,
        base,
    });
    kn_hle::pager::install(
        kn_hle::pager::Title {
            lock: base + p.lock,
            lock_fn: base + p.lock_fn,
            unlock_fn: base + p.unlock_fn,
            used: base + p.used,
            budget: base + p.budget,
            starved: base + p.starved,
            peak: base + p.peak,
            categories: base + p.categories,
        },
        kn_hle::modules::dstorage::destination_in_flight,
        budget,
    );
    for (name, f, hook) in replacements {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, its entries compared above, and no title code runs yet.
        match unsafe { kn_loader::replace(base + f.rva, f.entry, hook) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} replaced (stream pager)", f.rva),
            // With some replaced and not all, hand-outs and releases would
            // go to two allocators.
            Err(e) => panic!("{name} at title+{:#x} not replaced after its entry was compared: {e}; the pager would be \
                              half replaced", f.rva),
        }
    }
    Ok(())
}

/// The title's function that calls a render phase, as it was; the offset
/// of the phase's number in its record; and for each number the names of
/// its zone on the card's rows and of its zone on the recording thread.
static PHASE_INVOKE: AtomicUsize = AtomicUsize::new(0);
static PHASE_ID: AtomicUsize = AtomicUsize::new(0);
static PHASE_NAMES: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();

/// In place of the title's call of a render phase: the same call, with the
/// phase named to the layer for as long as it records
/// (`kn_hle::cardzones::title_records`), and a zone on this thread.
extern "system" fn phase_invoke(phase: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(PHASE_INVOKE.load(Ordering::Acquire)) };
    // SAFETY: the title's record of the phase, which it is about to read.
    let id = unsafe { ((phase + PHASE_ID.load(Ordering::Relaxed)) as *const u32).read_unaligned() };
    let names = PHASE_NAMES.get().and_then(|names| names.get(id as usize)).copied();
    let _zone = kn_tracy::Zone::named(names.map_or("title records a phase", |n| n.1));
    let before = kn_hle::cardzones::title_records(names.map(|n| n.0));
    let result = original(phase);
    kn_hle::cardzones::title_records(before);
    result
}

/// In a build that is a profiler's client: detours the title's call of a
/// render phase in the image at `base`, if it is a build we have it for,
/// so the zones of the card's time are grouped by the phase whose work
/// they are. Call before the title runs.
pub fn render_phases(blake3_hex: &str, base: usize) {
    if !kn_tracy::ON {
        return;
    }
    const WITHOUT: &str = "the zones of the card's time are not grouped by the title's phases";
    let Some(phases) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.render_phases) else {
        tracing::warn!("hook: none for this build (render phases): {WITHOUT}");
        return;
    };
    PHASE_ID.store(phases.id, Ordering::Relaxed);
    let _ = PHASE_NAMES.set(
        (0..256u32)
            .map(|id| -> (&'static str, &'static str) {
                let text = match phases.names.iter().find(|(n, _)| *n == id) {
                    Some((_, name)) => format!("phase {id}: {name}"),
                    None => format!("phase {id}"),
                };
                let recorded = format!("title records {text}");
                (Box::leak(text.into_boxed_str()), Box::leak(recorded.into_boxed_str()))
            })
            .collect(),
    );
    let f = phases.invoke;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, phase_invoke as *const () as usize, &PHASE_INVOKE) } {
        Ok(()) => tracing::debug!("hook: frame_render_phase_invoke at title+{:#x} (render phases)", f.rva),
        Err(e) => tracing::warn!("hook: frame_render_phase_invoke at title+{:#x} not placed: {e}; {WITHOUT} (render phases)", f.rva),
    }
}

/// `frame_render_phases_create` as it was.
static PHASES_CREATE: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_render_phases_create()`: the function, which ends
/// with the title's own wait for all its pipeline jobs, then the layer's
/// wait for the host pipelines of what it created
/// (`kn_gpu::pipeline`, `make::wait_until_all_made`).
extern "system" fn phases_created() -> u64 {
    // SAFETY: the function as it was; it takes no argument.
    let original: extern "system" fn() -> u64 = unsafe { std::mem::transmute(PHASES_CREATE.load(Ordering::Acquire)) };
    let result = original();
    kn_hle::modules::d3d12x::wait_until_all_made();
    result
}

/// Detours the routine that builds the title's render phases in the image
/// at `base`, if it is a build we have it for: the title then waits there
/// for the host pipelines too, and its world does not start before they
/// are made. Call before the title runs.
pub fn render_phases_create(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a first run's world starts while its pipelines are still being made";
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.render_phases_create) else {
        tracing::warn!("hook: none for this build (frame_render_phases_create): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, phases_created as *const () as usize, &PHASES_CREATE) } {
        Ok(()) => tracing::debug!("hook: frame_render_phases_create at title+{:#x} (held until every pipeline is made)", f.rva),
        Err(e) => tracing::warn!("hook: frame_render_phases_create at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
    }
}

/// `frame_game_state_ingame_tick_q` as it was.
static INGAME_TICK: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_game_state_ingame_tick_q(state)`: the driver's Anti-Lag
/// 2 update just before the tick reads the pad (`kn_gpu::antilag`), then
/// the driver's sleep with the start of a frame's simulation and that
/// simulation's end (`kn_gpu::reflex`).
///
/// Anti-Lag 2 goes first, as the SDK asks for its `Update` immediately
/// before the input is read. The two are never on together on one card (a
/// card has NVAPI's driver or AMD's, not both), but the order stays fixed
/// for the day one does.
extern "system" fn ingame_ticking(state: usize) -> usize {
    // SAFETY: the function as it was; its caller passes the state alone.
    let original: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(INGAME_TICK.load(Ordering::Acquire)) };
    #[cfg(windows)]
    kn_hle::antilag::tick_start();
    kn_hle::reflex::tick_begin();
    let result = original(state);
    kn_hle::reflex::tick_end();
    result
}

/// `frame_post_frame_token` as it was.
static POST_FRAME_TOKEN: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_post_frame_token(token)`, which the render thread
/// calls as it begins a frame: the frame takes its number
/// (`kn_gpu::reflex`), a change of upscaler not yet taken asks for the
/// title's frame reset (`kn_gpu::dlss` `render_frame_begins`), then
/// the function, which posts the item the submit thread runs.
extern "system" fn frame_token_posting(token: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(POST_FRAME_TOKEN.load(Ordering::Acquire)) };
    kn_hle::reflex::frame_posted(token);
    kn_hle::dlss::render_frame_begins();
    original(token)
}

/// Detours the title's in-game tick and its render thread's posting of a
/// frame's token item in the image at `base`, if it is a build we have them
/// for: the driver's low latency mode then decides when a frame's
/// simulation starts, the frame's number goes with it to its present, and
/// the render thread's frame begin is where the upscaler asks for a frame reset
/// (the third place, the frame heaps' flip, is a heap event's hook). Call
/// before the title runs.
pub fn reflex(blake3_hex: &str, base: usize) {
    let hooks = kn_game::hooks::hooks(blake3_hex);
    const NO_TICK: &str = "Reflex's markers have no simulation and its sleep is not called";
    const NO_POST: &str = "no present carries its tick's frame number, and a change of upscaler waits for the next start";
    let places = [
        ("frame_game_state_ingame_tick_q", hooks.and_then(|h| h.ingame_tick), ingame_ticking as *const () as usize, &INGAME_TICK, NO_TICK),
        ("frame_post_frame_token", hooks.and_then(|h| h.post_frame_token), frame_token_posting as *const () as usize, &POST_FRAME_TOKEN, NO_POST),
    ];
    for (name, function, replacement, original, without) in places {
        let Some(f) = function else {
            tracing::warn!("hook: none for this build ({name}): {without}");
            continue;
        };
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, replacement, original) } {
            Ok(()) => {
                tracing::debug!("hook: {name} at title+{:#x} (Reflex)", f.rva);
                if std::ptr::eq(original, &POST_FRAME_TOKEN) {
                    kn_hle::dlss::render_thread_hooked();
                }
            }
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e}; {without}", f.rva),
        }
    }
}

/// The two functions that bind a global block's shared table, as they
/// were; where the title's byte per block is and how many blocks there are;
/// the lock one thread holds while a block's table is rewritten; first
/// binds that took the lock, and those of them that found another thread
/// holding it.
static GLOBAL_TABLE_BINDS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static GLOBAL_TABLE_WRITTEN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static GLOBAL_TABLE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static GLOBAL_TABLE_COUNTS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
thread_local! {
    /// This thread is inside a bind that holds the lock (a block's setter
    /// may bind another block).
    static GLOBAL_TABLE_INSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// In place of `desc_global_table_bind_gfx_q(context, block)` and
/// `desc_global_table_bind_compute_q(context, block)`: the function, with
/// one thread at a time in it while the block's byte says its table is not
/// written this frame. The first thread rewrites the table and sets the
/// byte; the others wait, find the byte set and bind the address alone, so
/// no thread rewrites a table that another already records draws from
/// (`kn_game::hooks::GlobalTables`). A bind that finds the byte set
/// takes no lock: the byte is set after the last entry is written.
///
/// The title takes no lock here: two threads that find the byte clear both
/// rewrite the table, and a rewrite first writes the entry of the render
/// slot's state as the null view and then puts a view of a fresh copy
/// there. The console's card reads the entries when the lists run, after
/// every rewrite; the layer reads them as each draw is recorded
/// (`kn_gpu` `table_lists`), where a draw on one thread met another
/// thread's rewrite and read that entry as null for one frame.
fn global_table_bound<const N: usize>(context: u64, block: u64) -> u64 {
    // SAFETY: the function as it was, two integer arguments.
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(GLOBAL_TABLE_BINDS[N].load(Ordering::Acquire)) };
    let index = block as u32 as usize;
    let written = index < GLOBAL_TABLE_WRITTEN[1].load(Ordering::Relaxed)
        // SAFETY: the title's array of a byte per block, in its image.
        && unsafe { ((GLOBAL_TABLE_WRITTEN[0].load(Ordering::Relaxed) + index) as *const u8).read_volatile() } & 1 != 0;
    if written || GLOBAL_TABLE_INSIDE.get() {
        return original(context, block);
    }
    let held = match GLOBAL_TABLE_LOCK.try_lock() {
        Ok(held) => held,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let waited = GLOBAL_TABLE_COUNTS[1].fetch_add(1, Ordering::Relaxed) + 1;
            if waited.is_power_of_two() {
                tracing::debug!(
                    "global tables: a frame's first bind found another thread in one {waited} times so far, of {} \
                     first binds",
                    GLOBAL_TABLE_COUNTS[0].load(Ordering::Relaxed) + 1
                );
            }
            GLOBAL_TABLE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
        }
    };
    GLOBAL_TABLE_COUNTS[0].fetch_add(1, Ordering::Relaxed);
    GLOBAL_TABLE_INSIDE.set(true);
    let result = original(context, block);
    GLOBAL_TABLE_INSIDE.set(false);
    drop(held);
    result
}

extern "system" fn global_table_bound_gfx(context: u64, block: u64) -> u64 {
    global_table_bound::<0>(context, block)
}

extern "system" fn global_table_bound_compute(context: u64, block: u64) -> u64 {
    global_table_bound::<1>(context, block)
}

/// Detours the two functions that bind a global block's shared table in
/// the image at `base`, if it is a build we have them for, so that one
/// thread rewrites a block's table in a frame and no other thread records
/// from it meanwhile. Call before the title runs.
pub fn global_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "threads that record may rewrite a shared table of views while another reads it";
    let Some(tables) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.global_tables) else {
        tracing::warn!("hook: none for this build (global tables): {WITHOUT}");
        return;
    };
    GLOBAL_TABLE_WRITTEN[0].store(base + tables.written, Ordering::Relaxed);
    GLOBAL_TABLE_WRITTEN[1].store(tables.blocks, Ordering::Relaxed);
    let binds = [
        ("desc_global_table_bind_gfx_q", global_table_bound_gfx as *const () as usize),
        ("desc_global_table_bind_compute_q", global_table_bound_compute as *const () as usize),
    ];
    for (((name, hook), f), original) in binds.into_iter().zip(&tables.binds).zip(&GLOBAL_TABLE_BINDS) {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (global tables)", f.rva),
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e}; {WITHOUT} (global tables)", f.rva),
        }
    }
}

/// The two fill functions as they were (graphics, async compute).
static TABLE_FILLS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static TABLE_FILL_NULL_CBV: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn fast_table_fill_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        kn_core::env_os("FAST_TABLE_FILL")
            .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
    })
}

#[inline(always)]
unsafe fn copy_desc_32b(dst: *mut u8, src: *const u8) {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{_mm_loadu_si128, _mm_storeu_si128};
        let lo = _mm_loadu_si128(src.cast());
        let hi = _mm_loadu_si128(src.add(16).cast());
        _mm_storeu_si128(dst.cast(), lo);
        _mm_storeu_si128(dst.add(16).cast(), hi);
    }
    #[cfg(not(target_arch = "x86_64"))]
    unsafe {
        std::ptr::copy_nonoverlapping(src, dst, 32);
    }
}

/// Software-prefetched 256-bit fast path for `descriptor_table_fill` (`+0x4d9efd0`):
/// hoists `srv`/`uav`/`cbv` counts, prefetches 2 slots ahead across the 75 KiB
/// binding block arrays to hide L2/L3 pointer-chasing latency on multi-core CPUs,
/// and falls back cleanly to `original` whenever any dirty/null-resolve edge case
/// is encountered.
#[inline(always)]
unsafe fn try_fast_table_fill_gfx(block: u64, layout: u64, table: u64, null_cbv_slot: usize) -> bool {
    if block < 0x1_3000 || layout == 0 || table == 0 || null_cbv_slot == 0 {
        return false;
    }
    unsafe {
        let lp = layout as *const u8;
        if (*lp.add(10) | *lp.add(12)) != 0 {
            return false;
        }
        let srv_n = *lp.add(11) as usize;
        let uav_n = *lp.add(13) as usize;
        let cbv_n = *lp.add(15) as usize;
        let words = lp.add(24).cast::<u32>();
        let bp = block as *const u8;
        let tp = table as *mut u8;

        // 1. SRVs: dirty u16 at `bp - 0xC580 + slot*2`, view* at `bp - 0x12740 + slot*8`, desc at `[view + 0x18]`.
        // Two-stage prefetch (`i + 4` slot view pointer, `i + 2` target `[view + 0x18]` cache line)
        // pipelines both pointer-chasing hops across Zen 5 / single-channel DDR5 MSHRs.
        let srv_dirty = bp.sub(0xC580).cast::<u16>();
        let srv_views = bp.sub(0x1_2740).cast::<usize>();
        for i in 0..srv_n {
            #[cfg(target_arch = "x86_64")]
            {
                if i + 4 < srv_n {
                    let look4 = (words.add(i + 4).read_unaligned() & 0x7FF) as usize;
                    std::arch::x86_64::_mm_prefetch(
                        srv_views.add(look4).cast::<i8>(),
                        std::arch::x86_64::_MM_HINT_T0,
                    );
                }
                if i + 2 < srv_n {
                    let look2 = (words.add(i + 2).read_unaligned() & 0x7FF) as usize;
                    let v2 = srv_views.add(look2).read_unaligned();
                    if v2 >= 0x1_0000 {
                        std::arch::x86_64::_mm_prefetch(
                            (v2 + 0x18) as *const i8,
                            std::arch::x86_64::_MM_HINT_T0,
                        );
                    }
                }
            }
            let w = words.add(i).read_unaligned();
            let slot = (w & 0x7FF) as usize;
            if srv_dirty.add(slot).read_unaligned() != 0 {
                return false;
            }
            let view = srv_views.add(slot).read_unaligned();
            if view == 0 {
                return false;
            }
            let src = *((view + 0x18) as *const *const u8);
            let dst_off = ((w >> 11) & 0x7FE0) as usize;
            copy_desc_32b(tp.add(dst_off), src);
        }

        // 2. UAVs: view* at `bp - 0xEDC0 + slot*8`, desc at `[view + 0x18]`.
        let uav_words = words.add(srv_n);
        let uav_views = bp.sub(0xEDC0).cast::<usize>();
        for i in 0..uav_n {
            #[cfg(target_arch = "x86_64")]
            {
                if i + 4 < uav_n {
                    let look4 = (uav_words.add(i + 4).read_unaligned() & 0x7FF) as usize;
                    std::arch::x86_64::_mm_prefetch(
                        uav_views.add(look4).cast::<i8>(),
                        std::arch::x86_64::_MM_HINT_T0,
                    );
                }
                if i + 2 < uav_n {
                    let look2 = (uav_words.add(i + 2).read_unaligned() & 0x7FF) as usize;
                    let v2 = uav_views.add(look2).read_unaligned();
                    if v2 >= 0x1_0000 {
                        std::arch::x86_64::_mm_prefetch(
                            (v2 + 0x18) as *const i8,
                            std::arch::x86_64::_MM_HINT_T0,
                        );
                    }
                }
            }
            let w = uav_words.add(i).read_unaligned();
            let slot = (w & 0x7FF) as usize;
            let view = uav_views.add(slot).read_unaligned();
            if view == 0 {
                return false;
            }
            let src = *((view + 0x18) as *const *const u8);
            let dst_off = ((w >> 11) & 0x7FE0) as usize;
            copy_desc_32b(tp.add(dst_off), src);
        }

        // 3. CBVs: dirty u16 at `bp - 0xB6C0 + slot*2`, obj* at `bp - 0xD240 + slot*8`, desc* at `[obj + 0x38]` or `[null_cbv_slot]`.
        let cbv_words = uav_words.add(uav_n);
        let cbv_dirty = bp.sub(0xB6C0).cast::<u16>();
        let cbv_objs = bp.sub(0xD240).cast::<usize>();
        for i in 0..cbv_n {
            #[cfg(target_arch = "x86_64")]
            if i + 2 < cbv_n {
                let look2 = (cbv_words.add(i + 2).read_unaligned() & 0x7FF) as usize;
                let o2 = cbv_objs.add(look2).read_unaligned();
                if o2 >= 0x1_0000 {
                    std::arch::x86_64::_mm_prefetch(
                        (o2 + 0x38) as *const i8,
                        std::arch::x86_64::_MM_HINT_T0,
                    );
                }
            }
            let w = cbv_words.add(i).read_unaligned();
            let slot = (w & 0x7FF) as usize;
            if cbv_dirty.add(slot).read_unaligned() != 0 {
                return false;
            }
            let obj = cbv_objs.add(slot).read_unaligned();
            let desc_ptr_slot = if obj == 0 { null_cbv_slot } else { obj + 0x38 };
            let src = *(desc_ptr_slot as *const *const u8);
            if src.is_null() {
                return false;
            }
            let dst_off = ((w >> 11) & 0x7FE0) as usize;
            copy_desc_32b(tp.add(dst_off), src);
        }
    }
    true
}

/// In place of a descriptor table fill `fn(binding block, layout, table)`:
/// the function fills the table, then the layer is told the table and its
/// layout, for the bind that follows on this thread
/// (`kn_gpu::tablefill`).
fn table_filled<const N: usize>(block: u64, layout: u64, table: u64) -> u64 {
    if N == 0 && fast_table_fill_enabled() {
        let null_cbv = TABLE_FILL_NULL_CBV.load(Ordering::Relaxed);
        // SAFETY: `null_cbv` is set only for verified retail `0x4d9efd0`; if any
        // entry requires lazy resolution or null-SRV synthesis, falls back cleanly
        // to `original` which overwrites the freshly allocated transient table.
        if unsafe { try_fast_table_fill_gfx(block, layout, table, null_cbv) } {
            kn_hle::tablefill::filled(table, layout);
            return table;
        }
    }
    // SAFETY: the function as it was, three integer arguments; it returns
    // nothing, and `rax` is passed back as it comes.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TABLE_FILLS[N].load(Ordering::Acquire)) };
    let result = original(block, layout, table);
    kn_hle::tablefill::filled(table, layout);
    result
}

extern "system" fn table_filled_gfx(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<0>(block, layout, table)
}

extern "system" fn table_filled_compute(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<1>(block, layout, table)
}

/// Detours the two functions that fill a transient descriptor table in the
/// image at `base`, and places the title's array of persistent tables, so
/// that the layer is told what each table a draw binds holds. Without them
/// (another build, or a detour not placed) no transient table is described
/// and every draw or dispatch that reads one is dropped: the layer has no
/// other way to a table's contents. Call before the title runs.
pub fn descriptor_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "every draw or dispatch that reads a transient descriptor table is dropped";
    let Some(tables) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.descriptor_tables) else {
        tracing::error!("hook: none for this build (descriptor table fills): {WITHOUT}");
        return;
    };
    kn_hle::tablefill::persistent_tables(
        base + tables.objects,
        tables.count,
        base + tables.made,
        tables.layout_at,
        tables.table_at,
    );
    const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
    if blake3_hex == RETAIL_BUILD && tables.fills[0].rva == 0x4D9_EFD0 {
        TABLE_FILL_NULL_CBV.store(base + 0x75E_7598, Ordering::Relaxed);
    }
    let fills = [
        ("descriptor_table_fill", table_filled_gfx as *const () as usize),
        ("cctx_descriptor_table_fill_impl", table_filled_compute as *const () as usize),
    ];
    for (((name, hook), f), original) in fills.into_iter().zip(&tables.fills).zip(&TABLE_FILLS) {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (descriptor tables)", f.rva),
            Err(e) => tracing::error!("hook: {name} at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
        }
    }
}

/// The title's functions as they were, for the write-combined heap's
/// detours below.
#[cfg(feature = "diagnostics")]
static RING_LOCK: AtomicUsize = AtomicUsize::new(0);
static TEX_UNLOCK: AtomicUsize = AtomicUsize::new(0);
static RELEASE_PARTS: AtomicUsize = AtomicUsize::new(0);
static RING_FILL: AtomicUsize = AtomicUsize::new(0);
static BUFFER_RELEASE: AtomicUsize = AtomicUsize::new(0);
/// The functions that make rings whose members are taken, as they were.
static TAKEN_RINGS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
/// The functions that make rings whose members are buffer objects, as they
/// were.
static OBJECT_RINGS: [AtomicUsize; 1] = [const { AtomicUsize::new(0) }; 1];
/// The open-lock diagnostic's rings: where their globals are, and their
/// offsets in the image (their names).
#[cfg(feature = "diagnostics")]
static WATCHED_RINGS: [(AtomicUsize, AtomicUsize); 2] = [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 2];

/// A title buffer's fields the write-combined heap's events need, as
/// `kn_game::hooks::WcHeapWrites` lays them out, and its bind flags
/// (+0xE, two bytes) for the diagnostics.
///
/// # Safety
/// `resource` is a resource object the title passed to one of its
/// functions, alive for the call.
pub(crate) unsafe fn resource_at(resource: *const u8) -> kn_hle::wcheap::Resource {
    // SAFETY: by the contract, the object's header.
    unsafe {
        let count = resource.add(8).cast::<u32>().read_unaligned() as usize;
        let stride = (resource.add(0xC).cast::<u16>().read_unaligned() & 0xFFF) as usize;
        kn_hle::wcheap::Resource {
            mem_flags: resource.add(0x10).cast::<u16>().read_unaligned(),
            bind: resource.add(0xE).cast::<u16>().read_unaligned(),
            memory: resource.add(0x18).cast::<u64>().read_unaligned() as usize,
            len: count * stride,
        }
    }
}

/// A title lock as it is now (`rage_tex_lock`).
///
/// # Safety
/// `lock` is a lock the title passed to one of its functions, alive for
/// the call; its resource, if not null, is alive too.
pub(crate) unsafe fn lock_at(lock: *const u8) -> kn_hle::wcheap::Lock {
    // SAFETY: by the contract, the lock's 64 bytes and its resource.
    unsafe {
        let resource = lock.add(0x30).cast::<u64>().read_unaligned() as *const u8;
        kn_hle::wcheap::Lock {
            ptr: lock.cast::<u64>().read_unaligned() as usize,
            size: lock.add(0x18).cast::<u32>().read_unaligned() as usize,
            mode: lock.add(0x3C).read(),
            resource: (!resource.is_null()).then(|| resource_at(resource)),
        }
    }
}

/// In place of `gbuf_ring_lock_write(ring, lock) -> bool` (diagnostics
/// builds): the function (which ends in `tex_lock`, told above), then a
/// lock of a watched ring is told to the open-lock diagnostic.
#[cfg(feature = "diagnostics")]
extern "system" fn ring_locked(ring: usize, lock: *mut u8) -> u64 {
    // SAFETY: as above, two arguments.
    let original: extern "system" fn(usize, *mut u8) -> u64 =
        unsafe { std::mem::transmute(RING_LOCK.load(Ordering::Acquire)) };
    let result = original(ring, lock);
    if result & 0xff != 0 {
        watched_ring_locked(ring, lock);
    }
    result
}

/// A ring lock that succeeded, if the ring is one the open-lock
/// diagnostic watches: its member locked, its members and its counter.
#[cfg(feature = "diagnostics")]
fn watched_ring_locked(ring: usize, lock: *const u8) {
    for (global, name) in &WATCHED_RINGS {
        let global = global.load(Ordering::Relaxed);
        // SAFETY: the title's global, eight bytes in its mapped image.
        if global == 0 || unsafe { (global as *const usize).read_volatile() } != ring {
            continue;
        }
        // SAFETY: the ring the title locked and the lock it passed, alive
        // for this call (`rage_gpu_buffer_ring`: members +0, flags +0x18,
        // counter +0x20; the lock's resource +0x30; a member's memory
        // +0x18).
        unsafe {
            let ring_at = ring as *const u8;
            let count: u8 = if ring_at.add(0x18).cast::<u32>().read_unaligned() & 2 != 0 { 3 } else { 2 };
            let resource = lock.add(0x30).cast::<usize>().read_unaligned();
            let mut members = [0usize; 3];
            let mut member = None;
            for i in 0..count as usize {
                let buffer = ring_at.add(8 * i).cast::<usize>().read_unaligned();
                if buffer != 0 {
                    members[i] = (buffer as *const u8).add(0x18).cast::<usize>().read_unaligned();
                }
                if buffer == resource {
                    member = Some(i as u8);
                }
            }
            let counter = ring_at.add(0x20).cast::<u64>().read_unaligned();
            kn_hle::wcheap::watched_ring_locked(name.load(Ordering::Relaxed), ring, member, members, count, counter);
        }
        return;
    }
}

/// In place of `tex_unlock(lock)`: the end of the write window is told,
/// then the function runs with the lock's mode left for the Unmap it makes
/// (the texture events take it there: `tex_lock` never passes the mode to
/// the API), and the mode is taken back after it.
extern "system" fn tex_unlocking(lock: *mut u8) -> u64 {
    // SAFETY: as above, one argument; `rax` is passed back as it comes.
    let original: extern "system" fn(*mut u8) -> u64 =
        unsafe { std::mem::transmute(TEX_UNLOCK.load(Ordering::Acquire)) };
    // SAFETY: the lock the title passed, alive for this call.
    let l = unsafe { lock_at(lock) };
    kn_hle::wcheap::unlocking(l);
    kn_hle::texevents::unlocking(Some(l.mode));
    let result = original(lock);
    kn_hle::texevents::unlocking(None);
    result
}

/// In place of `gbuf_release(buffer)`: a buffer on borrowed memory is told
/// released (one that owns its memory is told by `gbuf_release_parts`,
/// which this calls) and a buffer over streamed memory ended, its piece
/// with it (`kn_gpu::pieces`: this is where the title ends a buffer
/// object's resource, from every class's destructor and for an object it
/// makes again); then the function runs.
extern "system" fn buffer_released(buffer: *const u8) -> u64 {
    // SAFETY: as above, one argument; `rax` passed back.
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(BUFFER_RELEASE.load(Ordering::Acquire)) };
    // SAFETY: the buffer the title passed, alive for this call.
    let resource = unsafe { resource_at(buffer) };
    kn_hle::pieces::ended(buffer as usize, resource.memory);
    kn_hle::wcheap::buffer_releasing(resource);
    original(buffer)
}

/// In place of `gbuf_ring_fill(ring, flags, factory) -> bool`: the buffers
/// created while it runs on this thread are ring members.
extern "system" fn ring_filled(ring: *mut u8, flags: u32, factory: *const u8) -> u64 {
    // SAFETY: as above, three arguments; `rax` passed back.
    let original: extern "system" fn(*mut u8, u32, *const u8) -> u64 =
        unsafe { std::mem::transmute(RING_FILL.load(Ordering::Acquire)) };
    kn_hle::wcheap::ring_filling(true);
    let result = original(ring, flags, factory);
    kn_hle::wcheap::ring_filling(false);
    result
}

/// In place of function `N` of those that make rings whose members are
/// taken (at most three arguments; the four argument registers are passed
/// as found): the ring members made while it runs on this thread are the
/// GPU's.
extern "system" fn taken_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; `rax` passed back.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TAKEN_RINGS[N].load(Ordering::Acquire)) };
    kn_hle::wcheap::taken_rings_making(true);
    let result = original(a, b, c, d);
    kn_hle::wcheap::taken_rings_making(false);
    result
}

/// In place of function `N` of those that make rings whose members are
/// buffer objects despite their bind (at most three arguments; the four
/// argument registers are passed as found): the ring members made while it
/// runs on this thread are in the CPU-written class.
extern "system" fn object_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; `rax` passed back.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(OBJECT_RINGS[N].load(Ordering::Acquire)) };
    kn_hle::wcheap::object_rings_making(true);
    let result = original(a, b, c, d);
    kn_hle::wcheap::object_rings_making(false);
    result
}

/// In place of `gbuf_release_parts(parts)`: the buffer's memory is told
/// released, then the function gives it back.
extern "system" fn buffer_parts_released(parts: *const u8) -> u64 {
    // SAFETY: as above, one argument; `rax` passed back.
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_PARTS.load(Ordering::Acquire)) };
    // SAFETY: the parts record the title passed, alive for this call.
    let (memory, cpu_kind) =
        unsafe { (parts.add(0x18).cast::<u64>().read_unaligned() as usize, parts.add(0x10).read()) };
    kn_hle::wcheap::released(memory, cpu_kind);
    original(parts)
}

/// Detours the write-combined heap's write windows (`gbuf_ring_lock_write`,
/// `tex_unlock`) and its buffers' release in the image at `base`, if it is
/// a build we have them for, and has the replacements of `tex_lock` and
/// `gbuf_create_resource` tell their events (`crate::pieces`): what they
/// say makes buffers there final for the host copies
/// (`kn_gpu::wcheap`). Call before the title runs.
pub fn wcheap_final(blake3_hex: &str, base: usize) {
    let Some(writes) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.wcheap) else {
        tracing::warn!("hook: none for this build (write-combined heap): nothing in the write-combined heap is final");
        return;
    };
    // The ends first: the release (without it a range would stay final
    // over memory handed to another owner), the unlock, then the lock's
    // event and the ring fill, then the creation's event. A failure leaves
    // the rest unplaced, and what is placed makes nothing final without
    // what follows it. The ring fill goes before the creation's event:
    // without it a ring member could not be told apart from a buffer the GPU
    // is given, and no creation is seen.
    let detours = [
        ("gbuf_release_parts", &writes.release, buffer_parts_released as *const () as usize, &RELEASE_PARTS),
        ("tex_unlock", &writes.unlock, tex_unlocking as *const () as usize, &TEX_UNLOCK),
        ("gbuf_ring_fill", &writes.ring_fill, ring_filled as *const () as usize, &RING_FILL),
    ];
    for (i, (name, f, hook, original)) in detours.into_iter().enumerate() {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; the hooks after it are not placed \
                     (write-combined heap)",
                    f.rva
                );
                if i == 2 {
                    crate::pieces::wcheap_hooked(false);
                }
                return;
            }
        }
    }
    crate::pieces::wcheap_hooked(true);
    // The rings whose members are taken: without a hook its rings'
    // members are mirrored ring members, as every other ring's.
    let hooks = [
        taken_rings_made::<0> as *const () as usize,
        taken_rings_made::<1> as *const () as usize,
        taken_rings_made::<2> as *const () as usize,
        taken_rings_made::<3> as *const () as usize,
    ];
    for ((f, hook), original) in writes.taken_rings.iter().zip(hooks).zip(&TAKEN_RINGS) {
        // SAFETY: as above.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: a creation of taken rings at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => tracing::warn!(
                "hook: a creation of taken rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }
    // The rings whose members are buffer objects: without a hook its rings'
    // members are mirrored ring members, as every other ring's with a
    // copy-destination bind.
    let hooks = [object_rings_made::<0> as *const () as usize];
    for ((f, hook), original) in writes.object_rings.iter().zip(hooks).zip(&OBJECT_RINGS) {
        // SAFETY: as above.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: a creation of object rings at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => tracing::warn!(
                "hook: a creation of object rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }
    // The open-lock diagnostic's rings and its detour of the ring lock.
    #[cfg(feature = "diagnostics")]
    {
        let watched = &writes.watched_rings;
        for ((global, name), &rva) in WATCHED_RINGS.iter().zip(watched.rings) {
            global.store(base + rva, Ordering::Relaxed);
            name.store(rva, Ordering::Relaxed);
        }
        kn_hle::wcheap::watch_rings(kn_hle::wcheap::RingWatch {
            tls_index: kn_loader::title_tls_index(),
            flags_at: watched.thread_flags,
            flags_mask: watched.thread_mask,
            live_counter: base + watched.live_counter,
            snapshot_counter: base + watched.snapshot_counter,
        });
        let f = &writes.ring_lock;
        let hook = ring_locked as *const () as usize;
        // SAFETY: as above.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &RING_LOCK) } {
            Ok(()) => tracing::debug!("hook: gbuf_ring_lock_write at title+{:#x} (write-combined heap, diagnostics)", f.rva),
            Err(e) => tracing::debug!(
                "hook: gbuf_ring_lock_write at title+{:#x} not placed: {e}; the watched rings' line is empty \
                 (write-combined heap, diagnostics)",
                f.rva
            ),
        }
    }
    // The release of a buffer on borrowed memory: without it no such
    // buffer is registered (`kn_gpu::wcheap::created_borrowed`), and
    // a piece ends only when its object is made again or the allocator
    // takes its memory back (so too where a failure above left this
    // unplaced).
    let f = &writes.buffer_release;
    let hook = buffer_released as *const () as usize;
    // SAFETY: as above.
    match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &BUFFER_RELEASE) } {
        Ok(()) => {
            kn_hle::wcheap::borrowed_releases_seen();
            tracing::debug!("hook: gbuf_release at title+{:#x} (write-combined heap; a piece's end)", f.rva);
        }
        Err(e) => tracing::warn!(
            "hook: gbuf_release at title+{:#x} not placed: {e}; no buffer on borrowed memory is registered \
             (write-combined heap), and no piece ends with its buffer object",
            f.rva
        ),
    }
}

/// The title's upscaler pick as it was, and where its caps are.
static PICK_MODE: AtomicUsize = AtomicUsize::new(0);
static UPSCALER_CAPS: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_upscaler_pick_mode() -> u32`: the function itself,
/// then where it picked the title's own upscaler (6) on a device that is
/// not a Series S, FidelityFX (7) under the same condition on the caps as
/// its Series S branch (0x40), read after the call (it fills them on first
/// use), while the settings have DLSS or FSR as the title last took them
/// (`kn_gpu::dlss` `answers`). FidelityFX is then answered by that.
extern "system" fn upscaler_mode_picked() -> u32 {
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, which takes nothing and returns the mode in eax.
    let original: extern "system" fn() -> u32 = unsafe { std::mem::transmute(PICK_MODE.load(Ordering::Acquire)) };
    let picked = original();
    // SAFETY: the title's global, a byte in its mapped image.
    let caps = unsafe { (UPSCALER_CAPS.load(Ordering::Relaxed) as *const u8).read_volatile() };
    let answered = if picked == 6 && caps & 0x40 != 0 && kn_hle::dlss::answers() { 7 } else { picked };
    kn_hle::dlss::mode_picked(picked, answered);
    answered
}

/// The title's viewport records, as addresses ([`camera_source`]).
static VIEWPORTS: std::sync::OnceLock<(kn_game::hooks::Viewports, usize, u32)> = std::sync::OnceLock::new();

/// The calling thread's block of the title's static thread-local data.
/// The title's code reads it as slot 0 of the thread's TLS array (it was
/// built as the process's executable); the loader maps the title as a
/// library with a TLS index of its own and redirects those loads
/// (`kn_loader::title_tls_index`), so code of ours that does what a
/// title function does takes the block from that index. Slot 0 is another
/// module's block: a write at a title offset there lands past its end, in
/// whatever the heap put behind it.
pub(crate) fn title_tls_block() -> usize {
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    let index = kn_loader::title_tls_index().unwrap_or(0) as usize;
    // SAFETY: the array has a slot for every TLS index of the process.
    unsafe { ((array + index * 8) as *const usize).read() }
}

/// The camera of the frame the calling thread draws, from the title's
/// viewport record: the one `pass_postfx_chain_q` takes its upscaler's
/// planes and field of view from, picked as it picks it (by the thread's
/// flags). For frame generation (`kn_gpu::dlssfg`), which checks it
/// against the dispatch.
fn camera() -> Option<kn_hle::dlssfg::Camera> {
    let (v, base, tls_index) = VIEWPORTS.get()?;
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    if array == 0 {
        return None;
    }
    // SAFETY: the thread's TLS array and, if the thread has one, the
    // title's static block in it (the dispatch is recorded by a thread of
    // the title's); the title's globals in its mapped image, the index
    // bounded so that the record read is inside it.
    unsafe {
        let block = ((array + 8 * *tls_index as usize) as *const usize).read();
        if block == 0 {
            return None;
        }
        let flags = ((block + v.thread_flags) as *const u32).read_unaligned();
        let index = ((base + v.index[usize::from(flags & v.thread_mask != 0)]) as *const i32).read_volatile();
        if !(0..16).contains(&index) {
            return None;
        }
        let record = base + v.table + index as usize * v.record;
        let matrix = ((record + v.camera) as *const [[f32; 4]; 4]).read_volatile();
        let [near, far, fov_degrees, aspect] = ((record + v.perspective) as *const [f32; 4]).read_volatile();
        Some(kn_hle::dlssfg::Camera { matrix, near, far, fov_degrees, aspect })
    }
}

/// Gives frame generation the title's camera, if this build's viewport
/// records are known; false if not. Call before the title runs.
pub fn camera_source(blake3_hex: &str, base: usize) -> bool {
    let Some(viewports) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.viewports) else {
        return false;
    };
    let Some(tls_index) = kn_loader::title_tls_index() else {
        return false;
    };
    let _ = VIEWPORTS.set((viewports, base, tls_index));
    kn_hle::dlssfg::set_camera_source(camera);
    // The game camera's owner is learnt in `perspective`: it is placed for
    // either.
    if kn_hle::vr::fov::wanted() || kn_hle::vr::sixdof::wanted() {
        perspective_hook(blake3_hex, base);
    }
    if kn_hle::vr::sixdof::wanted() {
        camera_apply_hook(blake3_hex, base);
    }
    if kn_hle::vr::sixdof::pairs_wanted() {
        game_timer_hook(blake3_hex, base);
    }
    if kn_hle::vr::aim::wanted() {
        shot_vector_hook(blake3_hex, base);
        gun_attach_hook(blake3_hex, base);
        palette_build_hook(blake3_hex, base);
        bone_matrix_hook(blake3_hex, base);
    }
    true
}

/// The title's `shot_vector` as it was.
static SHOT_VECTOR: AtomicUsize = AtomicUsize::new(0);

/// The title's `palette_build` as it was.
static PALETTE_BUILD: AtomicUsize = AtomicUsize::new(0);

/// In place of `palette_build(skeleton, out, flags, remap, count, b, b)`
/// (title+0x4E332B0): the same, with the player's arms posed onto the
/// controllers for it (`kn_hle::arms`).
extern "system" fn palette_build(
    skeleton: usize,
    out: usize,
    flags: u32,
    remap: usize,
    count: u16,
    b6: u8,
    b7: u8,
) -> usize {
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, with this signature.
    let original: extern "system" fn(usize, usize, u32, usize, u16, u8, u8) -> usize =
        unsafe { std::mem::transmute(PALETTE_BUILD.load(Ordering::Acquire)) };
    let saved = kn_hle::arms::before(skeleton, out);
    let r = original(skeleton, out, flags, remap, count, b6, b7);
    kn_hle::arms::after(saved);
    r
}

/// The title's `gun_attach` as it was.
static GUN_ATTACH: AtomicUsize = AtomicUsize::new(0);

/// In place of `gun_attach(entity, out, flag) -> bool` (title+0x4FAA1D0):
/// the same, then, when it gave a matrix, `kn_hle::aimtarget::gun_placed`.
extern "system" fn gun_attach(entity: usize, out: *mut [[f32; 4]; 4], flag: u8) -> u8 {
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, with this signature.
    let original: extern "system" fn(usize, *mut [[f32; 4]; 4], u8) -> u8 =
        unsafe { std::mem::transmute(GUN_ATTACH.load(Ordering::Acquire)) };
    let r = original(entity, out, flag);
    if r != 0 {
        kn_hle::aimtarget::gun_placed(entity, out);
    }
    r
}

fn gun_attach_hook(blake3_hex: &str, base: usize) {
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.gun_attach) else {
        println!("vr             the gun on the controller: no gun_attach for this build");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            gun_attach as *const () as usize,
            &GUN_ATTACH,
        )
    } {
        Ok(()) => tracing::info!("hook: gun_attach at title+{:#x} (VR gun on the controller)", f.rva),
        Err(e) => println!(
            "vr             the gun on the controller: gun_attach at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
}

/// The title's `bone_matrix` as it was.
static BONE_MATRIX: AtomicUsize = AtomicUsize::new(0);

/// In place of `bone_matrix(skeleton, bone, out)` (title+0x4EC0A70): the
/// same, then `kn_hle::arms::bone_got` (what the player wears on a wrist
/// moved with the hand).
extern "system" fn bone_matrix(skeleton: usize, bone: i32, out: *mut [[f32; 4]; 4]) -> usize {
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, with this signature.
    let original: extern "system" fn(usize, i32, *mut [[f32; 4]; 4]) -> usize =
        unsafe { std::mem::transmute(BONE_MATRIX.load(Ordering::Acquire)) };
    let r = original(skeleton, bone, out);
    kn_hle::arms::bone_got(skeleton, bone, out);
    r
}

fn bone_matrix_hook(blake3_hex: &str, base: usize) {
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.bone_matrix) else {
        println!("vr             what is worn on a wrist: no bone_matrix for this build");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            bone_matrix as *const () as usize,
            &BONE_MATRIX,
        )
    } {
        Ok(()) => tracing::info!(
            "hook: bone_matrix at title+{:#x} (VR hands: what is worn on a wrist)",
            f.rva
        ),
        Err(e) => println!(
            "vr             what is worn on a wrist: bone_matrix at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
}

/// The title's `palette_build_too` as it was.
static PALETTE_BUILD_TOO: AtomicUsize = AtomicUsize::new(0);

/// In place of `palette_build_too(out, skeleton, remap, count, flag)`
/// (title+0x534D620): the same, with the arms posed as for `palette_build`.
extern "system" fn palette_build_too(
    out: usize,
    skeleton: usize,
    remap: usize,
    count: u32,
    flag: u8,
) -> usize {
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, with this signature.
    let original: extern "system" fn(usize, usize, usize, u32, u8) -> usize =
        unsafe { std::mem::transmute(PALETTE_BUILD_TOO.load(Ordering::Acquire)) };
    let saved = kn_hle::arms::before(skeleton, out);
    let r = original(out, skeleton, remap, count, flag);
    kn_hle::arms::after(saved);
    r
}

fn palette_build_hook(blake3_hex: &str, base: usize) {
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.palette_build) else {
        println!("vr             the hands on the controllers: no palette_build for this build");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            palette_build as *const () as usize,
            &PALETTE_BUILD,
        )
    } {
        Ok(()) => tracing::info!("hook: palette_build at title+{:#x} (VR hands)", f.rva),
        Err(e) => println!(
            "vr             the hands on the controllers: palette_build at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
    if let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.palette_build_too) {
        // SAFETY: as above.
        match unsafe {
            kn_loader::detour(
                base + f.rva,
                f.entry,
                f.rip_relative,
                palette_build_too as *const () as usize,
                &PALETTE_BUILD_TOO,
            )
        } {
            Ok(()) => tracing::info!("hook: palette_build_too at title+{:#x} (VR hands)", f.rva),
            Err(e) => println!(
                "vr             the hands on the controllers: palette_build_too at title+{:#x} not placed: {e}",
                f.rva
            ),
        }
    }
}

/// In place of `shot_vector(weapon_info, shooter, matrix, start, end, six
/// flags)` (title+0x103BC40): the same, and for the local player in VR
/// `immersive` first person, its start and end along the right controller
/// instead (`kn_hle::vr::aim`).
#[allow(clippy::too_many_arguments)]
extern "system" fn shot_vector(
    info: usize,
    shooter: usize,
    matrix: usize,
    start: *mut [f32; 4],
    end: *mut [f32; 4],
    f6: u8,
    f7: u8,
    f8: u8,
    f9: u8,
    f10: u8,
    f11: u8,
) -> u32 {
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, with this signature.
    let original: extern "system" fn(
        usize,
        usize,
        usize,
        *mut [f32; 4],
        *mut [f32; 4],
        u8,
        u8,
        u8,
        u8,
        u8,
        u8,
    ) -> u32 = unsafe { std::mem::transmute(SHOT_VECTOR.load(Ordering::Acquire)) };
    let r = original(info, shooter, matrix, start, end, f6, f7, f8, f9, f10, f11);
    if shooter != 0
        && !start.is_null()
        && !end.is_null()
        && kn_hle::vehicle::local_player() == Some(shooter)
        && kn_hle::firstperson::on_player()
    {
        // SAFETY: the title's two vectors, just written by its function.
        unsafe {
            let (s, e) = (start.read_unaligned(), end.read_unaligned());
            if let Some((from, to)) = kn_hle::vr::aim::shot([s[0], s[1], s[2]], [e[0], e[1], e[2]])
            {
                start.write_unaligned([from[0], from[1], from[2], s[3]]);
                end.write_unaligned([to[0], to[1], to[2], e[3]]);
            }
        }
    }
    r
}

fn shot_vector_hook(blake3_hex: &str, base: usize) {
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.shot_vector) else {
        println!("vr             weapons aim with the camera: no shot_vector for this build");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            shot_vector as *const () as usize,
            &SHOT_VECTOR,
        )
    } {
        Ok(()) => tracing::info!("hook: shot_vector at title+{:#x} (VR controller aiming)", f.rva),
        Err(e) => println!(
            "vr             weapons aim with the camera: shot_vector at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
}

/// The title's `viewport_perspective` as it was.
static PERSPECTIVE: AtomicUsize = AtomicUsize::new(0);

/// In place of `viewport_perspective(viewport, fov, aspect, near, far,
/// flag)`: the same, with the field of view VR `immersive` asks for its
/// caller (`kn_hle::vr::fov`), known by the return address.
extern "system" fn perspective(
    viewport: usize,
    fov: f32,
    aspect: f32,
    near: f32,
    far: f32,
    flag: u8,
) -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn RtlCaptureStackBackTrace(
            frames_to_skip: u32,
            frames_to_capture: u32,
            back_trace: *mut *mut c_void,
            back_trace_hash: *mut u32,
        ) -> u16;
    }
    let mut site: *mut c_void = std::ptr::null_mut();
    // SAFETY: one frame into a local; the frame skipped is this function's
    // own, so the one captured is the title's call.
    let site = if unsafe { RtlCaptureStackBackTrace(1, 1, &mut site, std::ptr::null_mut()) } == 1 {
        site as usize
    } else {
        0
    };
    let asked = fov;
    let fov = kn_hle::vr::fov::asked(site, fov);
    if kn_hle::vr::fov::is_game(site) {
        // The camera whose apply this is, is the game's (`camera_applied`).
        let owner = APPLYING.with(|a| a.get());
        if owner != 0 {
            GAME_OWNER.store(owner, Ordering::Relaxed);
        }
    }
    if fov != asked && flag != 0 {
        // The game camera's wrapper (title+0x875AF0) sets the second
        // projection (+0x6E0: near, far, field of view, aspect) itself and
        // asks this to leave it: widened the same, else what is drawn from
        // one and decided from the other disagree at the edges.
        let second = (viewport + 0x6E8) as *mut f32;
        // SAFETY: the viewport the title passed, which has the field.
        unsafe {
            if (second.read_unaligned() - asked).abs() < 0.01 {
                second.write_unaligned(fov);
            }
        }
    }
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, with this signature.
    let original: extern "system" fn(usize, f32, f32, f32, f32, u8) -> usize =
        unsafe { std::mem::transmute(PERSPECTIVE.load(Ordering::Acquire)) };
    original(viewport, fov, aspect, near, far, flag)
}

std::thread_local! {
    /// The camera owner whose `camera_apply` this thread is in (0: none).
    static APPLYING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The owner (`camera_apply`'s first argument) of the game camera: the one
/// whose apply called `viewport_perspective` from its learnt place.
static GAME_OWNER: AtomicUsize = AtomicUsize::new(0);

/// The title's `camera_apply` as it was.
static CAMERA_APPLY: AtomicUsize = AtomicUsize::new(0);

/// A camera frame's bytes that `camera_apply` and what it calls read (to
/// `+0xA8`), aligned as the title's are (it reads the rows with `vmovdqa`).
#[repr(C, align(16))]
struct CameraFrame([u8; 0xB0]);

/// In place of `camera_apply(owner, frame)` (title+0x874E80), which makes
/// a viewport's camera and projection from a camera frame (rows right,
/// forward, up and position at `+0x00..+0x40`, field of view, near and far
/// at `+0x50`): for the game camera, in VR `immersive` with
/// `KN_VR_6DOF=1`, the same with the position moved by the head
/// (`kn_hle::vr::sixdof`), in a copy. The game camera's global frame the
/// copy is made from (`camera_frame`) is moved the same, for what draws
/// from it apart from the viewport (the hair); the title's own position is
/// remembered, so a frame still holding the layer's is not moved twice, and
/// put back when the head no longer moves it.
extern "system" fn camera_applied(owner: usize, frame: *const u8) -> usize {
    // SAFETY: what the detour stored before this could be reached.
    let original: extern "system" fn(usize, *const u8) -> usize =
        unsafe { std::mem::transmute(CAMERA_APPLY.load(Ordering::Acquire)) };
    let before = APPLYING.with(|a| a.replace(owner));
    let mut copy = CameraFrame([0; 0xB0]);
    let mut given = frame;
    if owner == GAME_OWNER.load(Ordering::Relaxed) && !frame.is_null() {
        // SAFETY: the title's frame, read where `camera_apply` reads it.
        let (right, mut position) = unsafe {
            let f = frame as *const [f32; 4];
            (f.read_unaligned(), f.add(3).read_unaligned())
        };
        // The frame is the game camera's global one, copied: where the layer
        // moved that one and the title has not made it again since, the
        // title's own position is the one it had.
        let global = CAMERA_GLOBAL.load(Ordering::Relaxed);
        let mut last = GLOBAL_MOVED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((moved, own)) = *last
            && (0..3).all(|i| position[i].to_bits() == moved[i].to_bits())
        {
            position[..3].copy_from_slice(&own);
        }
        // The sector the position is within (its fourth float's bits, two
        // `i16`), as the viewport's camera adds it.
        let bits = position[3].to_bits();
        let scale = [0, 1].map(|i| f32::from_bits(SECTOR_SCALE[i].load(Ordering::Relaxed)));
        let sector = [
            f32::from(bits as u16 as i16) * scale[0],
            f32::from((bits >> 16) as u16 as i16) * scale[1],
        ];
        if let Some(moved) = kn_hle::vr::sixdof::camera_position(
            [right[0], right[1], right[2]],
            [position[0], position[1], position[2]],
            sector,
        ) {
            // SAFETY: as above, the bytes the function reads.
            unsafe { std::ptr::copy_nonoverlapping(frame, copy.0.as_mut_ptr(), 0xA8) };
            for (i, v) in moved.iter().enumerate() {
                copy.0[0x30 + i * 4..0x34 + i * 4].copy_from_slice(&v.to_le_bytes());
            }
            given = copy.0.as_ptr();
            // The global too, so what else reads the game camera's place
            // this frame (the hair) has the moved one.
            if global != 0 {
                // SAFETY: the game camera's global frame in the title's
                // `.data`, its position row.
                unsafe { ((global + 0x30) as *mut [f32; 3]).write_unaligned(moved) };
                *last = Some((moved, [position[0], position[1], position[2]]));
            }
        } else if global != 0
            && let Some((moved, own)) = last.take()
        {
            // Not moved now: the title's own place back, if the layer's is
            // still there.
            // SAFETY: as above.
            unsafe {
                let at = (global + 0x30) as *mut [f32; 3];
                if at.read_unaligned().map(f32::to_bits) == moved.map(f32::to_bits) {
                    at.write_unaligned(own);
                }
            }
        }
    }
    let r = original(owner, given);
    APPLYING.with(|a| a.set(before));
    r
}

/// The game camera's global frame (rows right, forward, up, position), 0
/// while not known.
static CAMERA_GLOBAL: AtomicUsize = AtomicUsize::new(0);

/// The position the layer last wrote into the global frame, and the title's
/// own it replaced.
static GLOBAL_MOVED: std::sync::Mutex<Option<([f32; 3], [f32; 3])>> = std::sync::Mutex::new(None);

/// What a camera frame's sector counts are scaled by (`f32` bits; 0 while
/// not known, when the frames' positions are taken as they are).
static SECTOR_SCALE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

fn camera_apply_hook(blake3_hex: &str, base: usize) {
    let Some(h) = kn_game::hooks::hooks(blake3_hex) else {
        return;
    };
    let Some(f) = h.camera_apply else {
        println!("vr             6DoF from the picture only: no camera_apply for this build");
        return;
    };
    if let Some(rva) = h.camera_frame {
        CAMERA_GLOBAL.store(base + rva, Ordering::Relaxed);
    }
    if let Some(rva) = h.camera_sector_scale {
        // SAFETY: two `f32` in the title's mapped image (its constants).
        let scale = unsafe { ((base + rva) as *const [f32; 2]).read_unaligned() };
        if scale.iter().all(|s| s.is_finite() && *s > 0.0 && *s < 1e5) {
            for (slot, s) in SECTOR_SCALE.iter().zip(scale) {
                slot.store(s.to_bits(), Ordering::Relaxed);
            }
        }
    }

    // SAFETY: as for `viewport_perspective`.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            camera_applied as *const () as usize,
            &CAMERA_APPLY,
        )
    } {
        Ok(()) => tracing::debug!("hook: camera_apply at title+{:#x} (VR immersive 6DoF)", f.rva),
        Err(e) => println!(
            "vr             6DoF from the picture only: camera_apply at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
}

/// The game's clock update as it was.
static TIMER_UPDATE: AtomicUsize = AtomicUsize::new(0);
/// Where the clocks keep their last count (`i64`), and the address of the
/// counter function's address.
static TIMER_LAST: AtomicUsize = AtomicUsize::new(0);
static TIMER_COUNTER: AtomicUsize = AtomicUsize::new(0);
/// Our copy of the clocks' longest step (`f32`, read by the time set
/// update in place of the title's constant), and the title's value.
static LONGEST_STEP: AtomicUsize = AtomicUsize::new(0);
static LONGEST_STEP_OWN: AtomicU32 = AtomicU32::new(0);

/// The game's clocks for a new frame, on its thread: in VR pairs, every
/// second frame is held still (`kn_hle::vr::sixdof::frame_begun`).
extern "system" fn timer_updated() {
    // SAFETY: what the detour stored before this could be reached.
    let original: extern "system" fn() =
        unsafe { std::mem::transmute(TIMER_UPDATE.load(Ordering::Acquire)) };
    let last_at = TIMER_LAST.load(Ordering::Relaxed);
    let counter_at = TIMER_COUNTER.load(Ordering::Relaxed);
    if last_at != 0 && counter_at != 0 {
        // SAFETY: the title's counter function (it writes an `i64` at its
        // argument), read from its pointer in `.data`, and the clocks' last
        // count there, which only this thread writes, in `original`.
        unsafe {
            let counter: extern "system" fn(*mut i64) -> i32 =
                std::mem::transmute((counter_at as *const usize).read_volatile());
            let mut now = 0i64;
            counter(&mut now);
            let last = (last_at as *const i64).read_volatile();
            if let Some(count) = kn_hle::vr::sixdof::frame_begun(last, now) {
                (last_at as *mut i64).write_volatile(count);
            }
        }
    }
    let step_at = LONGEST_STEP.load(Ordering::Relaxed);
    if step_at != 0 {
        let own = f32::from_bits(LONGEST_STEP_OWN.load(Ordering::Relaxed));
        // SAFETY: our `f32`, which the title reads on this thread only.
        unsafe { (step_at as *mut f32).write_volatile(kn_hle::vr::sixdof::longest_step(own)) };
    }
    original();
}

fn game_timer_hook(blake3_hex: &str, base: usize) {
    let Some(t) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.game_timer) else {
        println!("vr             eyes not in pairs: no game timer for this build");
        return;
    };
    // The longest step from a copy of ours, so a step can cover two frames.
    let load = base + t.longest_step_load;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`: 8 bytes of its code, and the constant they load.
    let (old, own) = unsafe {
        let old = (load as *const [u8; 8]).read_unaligned();
        let d = i32::from_le_bytes(old[4..].try_into().unwrap());
        let own = ((load as isize + 8 + d as isize) as *const f32).read_unaligned();
        (old, own)
    };
    if old[..4] != [0xC5, 0xFA, 0x10, 0x1D] || !(own > 0.0 && own < 1.0) {
        println!(
            "vr             eyes not in pairs: the clocks' longest step at title+{:#x} is other code",
            t.longest_step_load
        );
        return;
    }
    let Ok(ours) = kn_loader::near_data(load, 4) else {
        println!(
            "vr             eyes not in pairs: no room near title+{:#x}",
            t.longest_step_load
        );
        return;
    };
    let Ok(d) = i32::try_from(ours as i64 - (load as i64 + 8)) else {
        println!(
            "vr             eyes not in pairs: no room near title+{:#x}",
            t.longest_step_load
        );
        return;
    };
    // SAFETY: our 4 writable bytes.
    unsafe { (ours as *mut f32).write(own) };
    let mut new = old;
    new[4..].copy_from_slice(&d.to_le_bytes());
    // SAFETY: the instruction compared above, aimed at our copy; no title
    // code runs yet.
    if let Err(e) = unsafe { kn_loader::patch(load, &old, &new) } {
        println!(
            "vr             eyes not in pairs: title+{:#x} not patched: {e}",
            t.longest_step_load
        );
        return;
    }
    LONGEST_STEP_OWN.store(own.to_bits(), Ordering::Relaxed);
    LONGEST_STEP.store(ours, Ordering::Relaxed);
    TIMER_LAST.store(base + t.last_count, Ordering::Relaxed);
    TIMER_COUNTER.store(base + t.counter, Ordering::Relaxed);
    let f = t.update;
    // SAFETY: as for `viewport_perspective`.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            timer_updated as *const () as usize,
            &TIMER_UPDATE,
        )
    } {
        Ok(()) => tracing::info!("hook: game clocks at title+{:#x} (VR eyes in pairs)", f.rva),
        Err(e) => println!(
            "vr             eyes not in pairs: game clocks at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
}

fn perspective_hook(blake3_hex: &str, base: usize) {
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.perspective) else {
        println!(
            "vr             game field of view stays the game's own: no viewport_perspective for this build"
        );
        return;
    };
    kn_hle::vr::fov::image_base(base);
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe {
        kn_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            perspective as *const () as usize,
            &PERSPECTIVE,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: viewport_perspective at title+{:#x} (VR immersive field of view)",
            f.rva
        ),
        Err(e) => println!(
            "vr             game field of view stays the game's own: viewport_perspective at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
}

/// The FidelityFX object's render size as it was.
static FSR_RENDER_SIZE: AtomicUsize = AtomicUsize::new(0);

/// The frame reset's callback that sets the sizes, as it was.
static RESET_SIZES: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_reset_cb_output_render_size()`: what the settings ask
/// of the upscaler is taken (`kn_gpu::dlss` `resetting`), then the function
/// itself, which asks the upscaler's pick and render size, as does every
/// callback of the reset after it.
extern "system" fn reset_sizes() {
    kn_hle::dlss::resetting();
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, which takes nothing and returns nothing.
    let original: extern "system" fn() = unsafe { std::mem::transmute(RESET_SIZES.load(Ordering::Acquire)) };
    original()
}

/// In place of `frame_upscaler_fsr_render_size`: the function itself, then
/// a render size of ours over its results. On a device that is not a
/// Series S the function gives the output size, which no state of the
/// title renders at (its own upscaler renders at 0.6667 of the output on
/// both consoles, its Series S branch here too) and whose render targets
/// the title's write-combined heap has no room for.
/// The render size on the path DLSS or FSR answers is the part of the output size
/// the settings ask for, on the title's grid (`kn_gpu::dlss`
/// `render_size`); the title's own on its consoles is 0.6667, DLSS Quality.
extern "system" fn fsr_render_size(fsr: usize, width: *mut i32, height: *mut i32, out_width: i32, out_height: i32) -> i32 {
    type Original = extern "system" fn(usize, *mut i32, *mut i32, i32, i32) -> i32;
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was.
    let original: Original = unsafe { std::mem::transmute(FSR_RENDER_SIZE.load(Ordering::Acquire)) };
    original(fsr, width, height, out_width, out_height);
    let (w, h) = kn_hle::dlss::render_size(out_width, out_height);
    // SAFETY: the two results the title's function has just written.
    unsafe {
        width.write(w);
        height.write(h);
    }
    h
}

/// Detours the title's upscaler pick in the image at `base` so that the
/// FidelityFX path is taken (`KN_UPSCALER`), and that path's render size;
/// false if not placed, which leaves the pick as it was. Call before the
/// title runs.
pub fn upscaler_mode(base: usize, mode: &kn_game::hooks::UpscalerMode) -> bool {
    UPSCALER_CAPS.store(base + mode.caps, Ordering::Relaxed);
    // The render size first: the path is not taken without it.
    let f = &mode.render_size;
    let entry = fsr_render_size as *const () as usize;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &FSR_RENDER_SIZE) } {
        Ok(()) => tracing::debug!(
            "hook: frame_upscaler_fsr_render_size at title+{:#x} (KN_UPSCALER): the settings' part of the output size",
            f.rva
        ),
        Err(e) => {
            println!("dlss           not used: frame_upscaler_fsr_render_size at title+{:#x} not placed: {e}", f.rva);
            kn_hle::dlss::not_used("a hook of the title's upscaler was not placed");
            return false;
        }
    }
    let f = &mode.pick;
    let entry = upscaler_mode_picked as *const () as usize;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &PICK_MODE) } {
        Ok(()) => {
            tracing::debug!(
                "hook: frame_upscaler_pick_mode at title+{:#x} (KN_UPSCALER): the FidelityFX path, answered by DLSS or FSR",
                f.rva
            );
            // The frame reset last: a change of the settings while the
            // title runs needs it, the start does not.
            let f = &mode.reset_sizes;
            let entry = reset_sizes as *const () as usize;
            // SAFETY: as above.
            match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &RESET_SIZES) } {
                Ok(()) => {
                    kn_hle::dlss::reset_hooked(base + mode.reset_request);
                    kn_hle::settings::reset_request_at(base + mode.reset_request);
                    tracing::debug!(
                        "hook: frame_reset_cb_output_render_size at title+{:#x} (KN_UPSCALER): the settings' \
                         upscaler and render size taken at the title's frame reset",
                        f.rva
                    );
                }
                Err(e) => tracing::warn!(
                    "upscaler: frame_reset_cb_output_render_size at title+{:#x} not placed: {e}; a change of upscaler \
                     or its render size waits for the next start",
                    f.rva
                ),
            }
            true
        }
        Err(e) => {
            println!("dlss           not used: frame_upscaler_pick_mode at title+{:#x} not placed: {e}", f.rva);
            kn_hle::dlss::not_used("a hook of the title's upscaler was not placed");
            false
        }
    }
}

/// `xmem_alloc_wc_256_or_break` and `xmem_free_bvh` as they were.
static BVH_ALLOC: AtomicUsize = AtomicUsize::new(0);
static BVH_FREE: AtomicUsize = AtomicUsize::new(0);

/// In place of `xmem_alloc_wc_256_or_break(size)`: a host buffer's card address
/// (`kn_gpu::bvh::structure_block`), or what the function as it was makes, a block of the
/// write-combined heap.
extern "system" fn bvh_alloc(size: u64) -> u64 {
    kn_hle::bvh::structure_block(size, |size| {
        // SAFETY: the function as it was, which takes the size and returns the address.
        let original: extern "system" fn(u64) -> u64 =
            unsafe { std::mem::transmute(BVH_ALLOC.load(Ordering::Acquire)) };
        original(size)
    })
}

/// In place of `xmem_free_bvh(memory)`: the layer ends what it holds at the address
/// (`kn_gpu::bvh::structure_freed`), then the function as it was gives the memory back
/// unless it was a buffer of the layer's. The function returns nothing (it ends in jumps to
/// the two frees, or returns what a test left in `rax`; the callers read in the database call
/// it for nothing back), so 0 stands for it when it does not run.
extern "system" fn bvh_freed(memory: u64) -> u64 {
    if !kn_hle::bvh::structure_freed(memory) {
        return 0;
    }
    // SAFETY: the function as it was, which takes the address; its `rax` is passed back.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(BVH_FREE.load(Ordering::Acquire)) };
    original(memory)
}

/// Detours `xmem_alloc_wc_256_or_break` and `xmem_free_bvh` in the image at `base`, both or
/// neither (both entries compared first), and gives `kn_gpu::bvh` the structure arena's
/// global and the allocation-failure counts. True when both are in place: only then may the
/// builder's imports be hooked (`run.rs` `bvh_builder`), so that the title's structure memory
/// is the layer's buffers exactly when the layer builds the title's structures. Until the
/// imports are hooked the detours run the functions as they were. Call before the title runs.
pub fn bvh_memory(blake3_hex: &str, base: usize) -> bool {
    let hooks = kn_game::hooks::hooks(blake3_hex);
    let (Some(alloc), Some(free), Some(arena)) =
        (hooks.and_then(|h| h.bvh_alloc), hooks.and_then(|h| h.bvh_free), hooks.and_then(|h| h.bvh_arena))
    else {
        tracing::warn!("hook: none for this build (xmem_alloc_wc_256_or_break, xmem_free_bvh, g_mem_bvh_arena_q)");
        return false;
    };
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = [("xmem_alloc_wc_256_or_break", alloc), ("xmem_free_bvh", free)]
        .into_iter()
        .find(|(_, f)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f)) = differs {
        tracing::warn!("hook: {name} at title+{:#x} is not the code the table names", f.rva);
        return false;
    }
    kn_hle::bvh::arena_at(base + arena, hooks.and_then(|h| h.bvh_alloc_fail).map(|rva| base + rva));
    let placed = [
        ("xmem_alloc_wc_256_or_break", alloc, bvh_alloc as *const () as usize, &BVH_ALLOC),
        ("xmem_free_bvh", free, bvh_freed as *const () as usize, &BVH_FREE),
    ];
    for (name, f, hook, original) in placed {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`, its entry
        // compared above, and no title code runs yet. A detour placed before the other fails
        // runs the function as it was until the imports are hooked, which they then are not.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (host ray tracing)", f.rva),
            Err(e) => {
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                return false;
            }
        }
    }
    true
}

/// `desc_view_pool_free` as it was.
static VIEW_POOL_FREE: AtomicUsize = AtomicUsize::new(0);

/// In place of `desc_view_pool_free(slot)`: the layer is told that the
/// slot is no texture's any more; the slot's record is made to read as no
/// view and the slot is held back from the title's pool until no list in
/// flight can name it, when the function as it was pushes it
/// (`kn_gpu::slotfree`); then the layer is told that the slot holds no
/// view (`kn_gpu::descriptor`). The function's `rax` was its
/// compare-and-exchange's leftover, which no caller reads:
/// `desc_view_free_slot` and `gbuf_release_parts` return nothing, and
/// `desc_view_free_slot_nocheck` leaves `rax` as it came when the view has
/// no slot.
extern "system" fn view_pool_freed(slot: u64) -> u64 {
    kn_hle::view_slot_freeing(slot);
    kn_hle::slotfree::defer(slot);
    kn_hle::view_slot_freed(slot);
    0
}

/// Detours `desc_view_pool_free` in the image at `base`, if it is a build
/// we have it for: a view slot the title frees is told to the layer, which
/// no device call does. Call before the title runs.
pub fn view_pool_free(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a freed view slot is found by the sweep of the buffer views picked by index";
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.view_pool_free) else {
        tracing::warn!("hook: none for this build (desc_view_pool_free): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet.
    match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, view_pool_freed as *const () as usize, &VIEW_POOL_FREE) } {
        Ok(()) => {
            kn_hle::slotfree::placed(VIEW_POOL_FREE.load(Ordering::Acquire));
            tracing::debug!("hook: desc_view_pool_free at title+{:#x} (freed view slots, held back from the pool)", f.rva);
        }
        Err(e) => tracing::warn!("hook: desc_view_pool_free at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
    }
}

/// In place of `tex_stream_band_from_thresholds(d2, thresholds, n, scale)`:
/// the title's band (`kn_game::hooks` `Hooks::stream_band` has its
/// rule), less the levels the texture detail asks for
/// (`kn_hle::cardmem::texture_drop`), at least 0.
///
/// The title asks for a texture's levels by band, one mip level a band, 3
/// the finest, from its distance against thresholds four times apart (two
/// times in distance). So every band less k is every streamed texture asked
/// for k levels coarser at every distance: the finest k levels of those
/// near the camera, and as far out as their bands reach. Scaling the
/// thresholds instead (the title's free-memory scale, the view's scale
/// terms) moves the bands outward but leaves the nearest textures whole, and
/// misses paths that build thresholds without that term or shrinks the
/// range of entities streamed at all. The title drops the
/// levels through its own jobs and sets its own views; a texture whose
/// class has fewer levels is capped by the title after this, as before.
extern "system" fn stream_band(d2: f32, thresholds: *const f32, n: u32, scale: f32) -> u32 {
    let x = d2 * scale;
    // With none the title reads nothing (the pointer need not be one).
    let i = if n == 0 {
        0
    } else {
        // SAFETY: the title's `n` thresholds, as the function it replaces
        // reads them.
        let thresholds = unsafe { std::slice::from_raw_parts(thresholds, n as usize) };
        thresholds.iter().position(|&t| t > x).unwrap_or(n as usize)
    };
    let band = 3u32.saturating_sub(i as u32);
    band.saturating_sub(kn_hle::cardmem::texture_drop())
}

/// Replaces the title's band choice of streamed textures in the image at
/// `base` ([`stream_band`]), if it is a build we have it for: the texture
/// detail of the menu then takes effect. Call before the title runs.
pub fn stream_band_choice(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the texture detail option does nothing";
    let Some(f) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.stream_band) else {
        tracing::warn!("hook: none for this build (tex_stream_band_from_thresholds): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, its entry compared by
    // the call; the replacement has the function's signature and no title code runs yet.
    match unsafe { kn_loader::replace(base + f.rva, f.entry, stream_band as *const () as usize) } {
        Ok(()) => {
            kn_hle::cardmem::texture_drop_placed();
            tracing::debug!("hook: tex_stream_band_from_thresholds at title+{:#x} replaced (texture detail)", f.rva);
        }
        Err(e) => tracing::warn!("hook: tex_stream_band_from_thresholds at title+{:#x} not replaced: {e}; {WITHOUT}", f.rva),
    }
}

/// `frame_settings_mgr_apply` and `frame_settings_mgr_update` as they were.
static SETTINGS_APPLY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static SETTINGS_UPDATE: AtomicUsize = AtomicUsize::new(0);
/// `frame_settings_mgr_needs_update` as it was.
static SETTINGS_ASK: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_settings_mgr_apply(manager, settings, flag)`: the
/// layer's settings go into the block (`kn_hle::settings`), then the
/// function applies it. Every reader of the settings reads them from the
/// block this makes current.
extern "system" fn settings_applied(manager: usize, settings: usize, flag: u32) -> u64 {
    // SAFETY: the title's settings block, 0x6F8 bytes, which it is about to
    // read whole on this thread.
    unsafe { kn_hle::settings::applying(settings as *mut u8) };
    // SAFETY: the function as it was, with its own arguments.
    let original: extern "system" fn(usize, usize, u32) -> u64 =
        unsafe { std::mem::transmute(SETTINGS_APPLY.load(Ordering::Acquire)) };
    original(manager, settings, flag)
}

/// In place of `frame_settings_mgr_update(manager)`, in a diagnostics
/// build: counted (`kn_hle::settings`). The function takes its one
/// argument in rcx and returns in al.
#[cfg(feature = "diagnostics")]
extern "system" fn settings_updated(manager: usize) -> u64 {
    // SAFETY: the title's settings manager.
    unsafe { kn_hle::settings::updating(manager) };
    // SAFETY: the function as it was, with its argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(SETTINGS_UPDATE.load(Ordering::Acquire)) };
    original(manager)
}

/// In place of `frame_settings_mgr_needs_update(manager)`, the condition
/// of the update's node: a change of the layer's settings that takes
/// effect in this run goes to the manager's set first
/// (`kn_hle::settings::asking`), then the condition answers with what
/// the set left pending. One argument in rcx; `al` returned.
extern "system" fn settings_asked(manager: usize) -> u64 {
    // SAFETY: the title's settings manager, at the entry of its update's
    // condition.
    unsafe { kn_hle::settings::asking(manager) };
    // SAFETY: the function as it was, with its argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(SETTINGS_ASK.load(Ordering::Acquire)) };
    original(manager)
}

/// `pass_rain_collision_render_prepare_q` as it was.
static RAIN_PREPARE: AtomicUsize = AtomicUsize::new(0);

/// In place of `pass_rain_collision_render_prepare_q(phase)`: the function
/// copies the phase's view for its depth draws, then the layer copies the
/// height range that goes with that view (`kn_hle::rainrange`).
extern "system" fn rain_collision_prepared(phase: usize) -> u64 {
    // SAFETY: the function as it was, with its own argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(RAIN_PREPARE.load(Ordering::Acquire)) };
    let result = original(phase);
    // SAFETY: the rain collision phase object, whose prepare this is.
    unsafe { kn_hle::rainrange::prepared(phase) };
    result
}

/// In place of `pass_rain_collision_phase_get()` at the height map build's
/// two calls: the load after each reads the copy's top or bottom.
extern "system" fn rain_height_range_read() -> usize {
    kn_hle::rainrange::read()
}

/// Detours the rain collision phase's prepare and retargets the height
/// map build's two reads of the phase's height range in the image at
/// `base`, if it is a build we have them for: the build then turns a
/// frame's depth into heights with the range that depth was drawn with,
/// not with what the next tick has made of it (`kn_hle::rainrange`).
/// Call before the title runs.
pub fn rain_height_range(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the height map's build reads the range as the tick leaves it (heights off for a frame when it changes)";
    let Some(r) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.rain_height_range.as_ref()) else {
        tracing::warn!("hook: none for this build (rain height range): {WITHOUT}");
        return;
    };
    for site in &r.reads {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`.
        if unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, 5) } != site.bytes {
            tracing::warn!("hook: the height map build's call at title+{:#x} is not the code the table names: {WITHOUT}", site.rva);
            return;
        }
    }
    kn_hle::rainrange::hooked(r);
    let f = &r.prepare;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet.
    match unsafe {
        kn_loader::detour(base + f.rva, f.entry, f.rip_relative, rain_collision_prepared as *const () as usize, &RAIN_PREPARE)
    } {
        Ok(()) => tracing::debug!("hook: pass_rain_collision_render_prepare_q at title+{:#x} (the height range copied with the view)", f.rva),
        Err(e) => {
            tracing::warn!("hook: pass_rain_collision_render_prepare_q at title+{:#x} not placed: {e}; {WITHOUT}", f.rva);
            return;
        }
    }
    for site in &r.reads {
        // SAFETY: a direct call of this exact image, compared above; the hook has the called
        // function's signature; no title code runs yet.
        match unsafe { kn_loader::call_site(base + site.rva, &site.bytes, rain_height_range_read as *const () as usize) } {
            Ok(()) => tracing::debug!("hook: the height map build's call at title+{:#x} reads the copied height range", site.rva),
            Err(e) => panic!(
                "the height map build's call at title+{:#x} not changed after it was compared: {e}; its two reads would \
                 be of different ranges",
                site.rva
            ),
        }
    }
}

/// Detours the title's settings apply and its settings manager's update
/// in the image at `base`, if it is a build we have them for: the layer's
/// settings (the settings file and the menu, `kn_hle::settings`,
/// among them the frame-rate cap of `KN_FRAME_RATE`) reach the title
/// at its own points. Call before the title runs, after the settings are
/// loaded.
pub fn settings(blake3_hex: &str, base: usize) {
    let Some(m) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.settings.as_ref()) else {
        tracing::warn!("hook: none for this build (frame_settings_mgr_apply): the title's settings are not changed");
        return;
    };
    let f = &m.apply;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet.
    match unsafe {
        kn_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_applied as *const () as usize, &SETTINGS_APPLY)
    } {
        Ok(()) => tracing::debug!("hook: frame_settings_mgr_apply at title+{:#x} (settings)", f.rva),
        Err(e) => {
            tracing::warn!("settings: frame_settings_mgr_apply at title+{:#x} not placed: {e}; the title's settings are not changed", f.rva);
            return;
        }
    }
    let f = &m.needs_update;
    // SAFETY: as above.
    let live = match unsafe {
        kn_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_asked as *const () as usize, &SETTINGS_ASK)
    } {
        Ok(()) => {
            tracing::debug!("hook: frame_settings_mgr_needs_update at title+{:#x} (settings changed while the title runs)", f.rva);
            true
        }
        Err(e) => {
            tracing::warn!("settings: frame_settings_mgr_needs_update at title+{:#x} not placed: {e}; every change waits for the next start", f.rva);
            false
        }
    };
    #[cfg(feature = "diagnostics")]
    {
        let f = &m.update;
        // SAFETY: as above.
        match unsafe {
            kn_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_updated as *const () as usize, &SETTINGS_UPDATE)
        } {
            Ok(()) => tracing::debug!("hook: frame_settings_mgr_update at title+{:#x} (counted)", f.rva),
            Err(e) => tracing::debug!("settings: frame_settings_mgr_update at title+{:#x} not placed: {e}; its calls are not counted", f.rva),
        }
    }
    kn_hle::settings::hooked(m, live);
}

/// Holds the title's world LOD scale at the value the layer's `lod_scale`
/// option asked for, in the image at `base`, if it is a build we have them
/// for (`kn_game::hooks::LodScale`). The title's LOD start-up stores 1.0
/// into it (+0x1df504d) and a subsystem init stores 0.0 (+0x5c7c855), and
/// its per-frame consumer divides by it, so either would leave the setting
/// ignored (or the distances infinite) for the rest of the session. The
/// check runs inside the settings manager update's condition, which the
/// title asks every frame in the world; when that is not hooked, a thread
/// every half second instead. The metres global beside it (+0x6b520b0) is
/// only written by the title's own settings apply and never clobbered, so
/// the hold never writes it. Call before the title runs, after
/// `settings`.
pub fn lod_scale(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the title's LOD start-up wins after it runs";
    let Some(r) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.lod_scale.as_ref()) else {
        tracing::warn!("hook: none for this build (lod scale hold): {WITHOUT}");
        return;
    };
    kn_hle::settings::lod_scale_at(base + r.scale);
    kn_hle::settings::lod_metres_at(base + r.metres);
    if kn_hle::settings::live() {
        return;
    }
    tracing::info!(
        "settings: the update's condition is not watched: object detail distance held by a thread"
    );
    let started = std::thread::Builder::new().name("kn-lod".to_owned()).spawn(|| loop {
        kn_hle::settings::lod_scale_once();
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
    if let Err(error) = started {
        tracing::warn!(
            "settings: object detail distance is not held, its thread did not start: {error}"
        );
    }
}

#[cfg(test)]
mod lod_scale_tests {
    const RETAIL_BUILD: &str =
        "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

    /// The two globals are where the build keeps every write and read of
    /// them: the scale the LOD start-up resets and the metres the apply
    /// makes of it.
    #[test]
    fn the_globals_are_where_the_title_keeps_them() {
        let r = kn_game::hooks::hooks(RETAIL_BUILD)
            .and_then(|h| h.lod_scale)
            .expect("the build's entry");
        assert_eq!(r.scale, 0x0a15_e200);
        assert_eq!(r.metres, 0x06b5_20b0);
    }
}

mod fp_port;

/// Installs the native first-person view cycle, driver head-bone
/// vehicle camera attachment, and pause-menu first-person settings.
pub fn first_person(blake3_hex: &str, base: usize) {
    fp_port::install(blake3_hex, base);
}

static ORIG_PED_DESIRED_SCALE: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_SCENARIO_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEHICLE_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEHICLE_PARKED_DENSITY: AtomicUsize = AtomicUsize::new(0);

static HOOK_CROWD_CAP: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());
static HOOK_CROWD: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());
static HOOK_TRAFFIC: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());

macro_rules! pop_density_hook {
    ($name:ident, $orig:ident, $scale:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            core::arch::naked_asm!(
                "pushfq",
                "sub rsp, 0x20",
                "call qword ptr [rip + {orig}]",
                "vmulss xmm0, xmm0, dword ptr [rip + {scale}]",
                "add rsp, 0x20",
                "popfq",
                "ret",
                orig = sym $orig,
                scale = sym $scale,
            )
        }
    };
}

pop_density_hook!(ped_desired_scale_hook, ORIG_PED_DESIRED_SCALE, HOOK_CROWD_CAP);
pop_density_hook!(ped_density_hook, ORIG_PED_DENSITY, HOOK_CROWD);
pop_density_hook!(ped_scenario_density_hook, ORIG_PED_SCENARIO_DENSITY, HOOK_CROWD);
pop_density_hook!(vehicle_density_hook, ORIG_VEHICLE_DENSITY, HOOK_TRAFFIC);
pop_density_hook!(vehicle_parked_density_hook, ORIG_VEHICLE_PARKED_DENSITY, HOOK_TRAFFIC);

fn install_population_group(
    specs: &[(&str, &kn_game::hooks::Function, usize, &AtomicUsize)],
    mut place: impl FnMut(&str, &kn_game::hooks::Function, usize, &AtomicUsize) -> bool,
) -> bool {
    let mut placed = 0usize;
    for &(name, f, hook, slot) in specs {
        if place(name, f, hook, slot) {
            placed += 1;
        }
    }
    placed == specs.len()
}

/// Detours the title's population density getters in the image at `base` so
/// the crowd and traffic density sliders adjust ambient spawns live.
pub fn population(blake3_hex: &str, base: usize) {
    let Some(p) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.population.as_ref()) else {
        tracing::warn!("hook: none for this build (population): crowd/traffic sliders do nothing");
        kn_hle::population::mark_hooked(false, false);
        return;
    };
    let mut place =
        |name: &str, f: &kn_game::hooks::Function, hook: usize, slot: &AtomicUsize| -> bool {
            // SAFETY: exact verified prologues in mapped image `base` before title execution starts.
            match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, slot) } {
                Ok(()) => {
                    tracing::debug!("hook: {name} at title+{:#x}", f.rva);
                    true
                }
                Err(e) => {
                    tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                    false
                }
            }
        };
    let crowd_specs = [
        (
            "ped desired scale",
            &p.ped_desired_scale,
            ped_desired_scale_hook as *const () as usize,
            &ORIG_PED_DESIRED_SCALE,
        ),
        (
            "ped density",
            &p.ped_density,
            ped_density_hook as *const () as usize,
            &ORIG_PED_DENSITY,
        ),
        (
            "ped scenario density",
            &p.ped_scenario_density,
            ped_scenario_density_hook as *const () as usize,
            &ORIG_PED_SCENARIO_DENSITY,
        ),
    ];
    let traffic_specs = [
        (
            "vehicle density",
            &p.vehicle_density,
            vehicle_density_hook as *const () as usize,
            &ORIG_VEHICLE_DENSITY,
        ),
        (
            "vehicle parked density",
            &p.vehicle_parked_density,
            vehicle_parked_density_hook as *const () as usize,
            &ORIG_VEHICLE_PARKED_DENSITY,
        ),
    ];
    let crowd_ok = install_population_group(&crowd_specs, &mut place);
    let traffic_ok = install_population_group(&traffic_specs, &mut place);
    if !crowd_ok {
        tracing::warn!("hook: crowd population hooks incomplete; crowd_density stays locked at 1.0");
    }
    if !traffic_ok {
        tracing::warn!(
            "hook: traffic population hooks incomplete; traffic_density stays locked at 1.0"
        );
    }
    kn_hle::population::mark_hooked(crowd_ok, traffic_ok);
    kn_hle::population::set_hook_targets(&HOOK_CROWD_CAP, &HOOK_CROWD, &HOOK_TRAFFIC);
}

#[cfg(test)]
mod population_tests {
    use std::sync::atomic::AtomicUsize;

    use kn_game::hooks::Function;

    use super::install_population_group;

    #[test]
    fn install_population_group_requires_every_detour_in_group() {
        static S0: AtomicUsize = AtomicUsize::new(0);
        static S1: AtomicUsize = AtomicUsize::new(0);
        static S2: AtomicUsize = AtomicUsize::new(0);
        const F: Function = Function {
            rva: 0,
            entry: &[],
            rip_relative: &[],
        };
        let specs = [("a", &F, 1, &S0), ("b", &F, 2, &S1), ("c", &F, 3, &S2)];

        assert!(install_population_group(&specs, |_, _, _, _| true));
        assert!(!install_population_group(&specs, |name, _, _, _| name != "b"));
        assert!(!install_population_group(&specs, |_, _, _, _| false));
    }
}

fn turn_limit_switch_on(val: Option<&str>) -> bool {
    matches!(
        val.map(str::trim),
        Some(v) if v == "1"
            || v.eq_ignore_ascii_case("on")
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("yes")
    )
}

/// From SASKOMANDO (GPL-3.0, 3c3ed03):
/// takes out the title's limit on the camera's turn between two frames,
/// which made the motion vectors of fast turns far too short
/// (`kn_game::hooks::Hooks::turn_limit`; `KN_TURN_LIMIT=1` leaves it).
/// Call before the title runs.
pub fn turn_limit(blake3_hex: &str, base: usize) {
    let Some(l) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.turn_limit) else {
        tracing::warn!("hook: none for this build (turn limit): the motion vectors of fast turns stay short");
        return;
    };
    if turn_limit_switch_on(kn_core::env_var("KN_TURN_LIMIT").ok().as_deref()) {
        tracing::info!("hook: the title's limit on the camera's turn between frames is left (KN_TURN_LIMIT)");
        return;
    }
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet; the bytes are checked before they are changed.
    match unsafe { kn_loader::patch(base + l.rva, l.old, l.new) } {
        Ok(()) => tracing::info!("hook: motion vectors follow the camera through fast turns (title+{:#x})", l.rva),
        Err(e) => tracing::warn!("hook: the turn limit at title+{:#x} not patched: {e}; the motion vectors of fast turns stay short", l.rva),
    }
}

#[cfg(test)]
mod turn_limit_tests {
    use super::turn_limit_switch_on;

    #[test]
    fn turn_limit_escape_hatch_defaults_off_and_honors_enable_tokens() {
        assert!(!turn_limit_switch_on(None));
        assert!(!turn_limit_switch_on(Some("")));
        assert!(!turn_limit_switch_on(Some("0")));
        assert!(!turn_limit_switch_on(Some("off")));
        assert!(turn_limit_switch_on(Some("1")));
        assert!(turn_limit_switch_on(Some("on")));
        assert!(turn_limit_switch_on(Some("TRUE")));
        assert!(turn_limit_switch_on(Some(" yes ")));
    }
}

fn parse_weather_fix_enabled(val: Option<&str>) -> bool {
    !matches!(
        val.map(str::trim),
        Some(v) if v == "0"
            || v.eq_ignore_ascii_case("false")
            || v.eq_ignore_ascii_case("off")
            || v.eq_ignore_ascii_case("no")
    )
}

/// Unlocks natural weather cycle progression in the image at `base` (all-or-nothing
/// byte-verified across every site in `Hooks::weather_unlock`), unless disabled
/// via `KN_WEATHER_FIX=0`. Call before the title runs.
pub fn weather_progression_unlock(blake3_hex: &str, base: usize) {
    if !parse_weather_fix_enabled(kn_core::env_var("WEATHER_FIX").ok().as_deref()) {
        tracing::info!("hook: dynamic weather progression unlock disabled by KN_WEATHER_FIX=0");
        return;
    }
    let Some(sites) = kn_game::hooks::hooks(blake3_hex)
        .map(|h| h.weather_unlock)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    for site in sites {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`;
        // verify every byte window before writing anything.
        let got = unsafe {
            std::slice::from_raw_parts((base + site.verify_at) as *const u8, site.expected.len())
        };
        if got != site.expected {
            tracing::warn!(
                rva = format_args!("{:#x}", site.verify_at),
                "hook: dynamic weather progression unlock skipped (byte signature mismatch)"
            );
            return;
        }
    }
    for site in sites {
        let target_rva = site.verify_at + site.patch_offset;
        let old = &site.expected[site.patch_offset..site.patch_offset + site.replacement.len()];
        // SAFETY: full window verified above; no title thread runs yet.
        if let Err(e) = unsafe { kn_loader::patch(base + target_rva, old, site.replacement) } {
            tracing::warn!("hook: weather unlock site title+{target_rva:#x} failed: {e}");
            return;
        }
    }
    println!(
        "weather        dynamic weather progression unlocked ({} sites)",
        sites.len()
    );
    tracing::info!(
        sites = sites.len(),
        "hook: dynamic weather progression unlocked"
    );
}

#[cfg(test)]
mod weather_fix_tests {
    use super::parse_weather_fix_enabled;

    #[test]
    fn weather_fix_env_defaults_on_and_honors_disable_tokens() {
        assert!(parse_weather_fix_enabled(None));
        assert!(parse_weather_fix_enabled(Some("")));
        assert!(parse_weather_fix_enabled(Some("1")));
        assert!(parse_weather_fix_enabled(Some("on")));
        assert!(!parse_weather_fix_enabled(Some("0")));
        assert!(!parse_weather_fix_enabled(Some("off")));
        assert!(!parse_weather_fix_enabled(Some("FALSE")));
        assert!(!parse_weather_fix_enabled(Some(" no ")));
    }
}

/// Mip streaming's decisions as they were, for the diagnostics counts
/// (`kn_gpu::texevents::mips`): add entry, eligible, lower caps,
/// records' expiry, handle release, record init, owner band (the swap-in's
/// count is taken by its replacement, `crate::mips`).
#[cfg(feature = "diagnostics")]
static MIP_COUNTS: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];

/// # Safety
/// Slot `i` of [`MIP_COUNTS`] holds the function as it was, of type `F`.
#[cfg(feature = "diagnostics")]
unsafe fn mip_original<F: Copy>(i: usize) -> F {
    let at = MIP_COUNTS[i].load(Ordering::Acquire);
    // SAFETY: by the contract, a function pointer of type `F`.
    unsafe { std::mem::transmute_copy(&at) }
}

/// In place of `tex_mip_job_add_entry_q(job, texinfo, target, prio)`:
/// four register arguments, nothing read above its return address; `rax`
/// (0 added, 1 the job's pages, 2 its ring) passed back.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_add_entry(job: u64, texinfo: u64, target: u64, prio: u64) -> u64 {
    use kn_hle::texevents::mips;
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(0) };
    let queued = mips::queued(texinfo as usize);
    let outcome = original(job, texinfo, target, prio);
    mips::asked(texinfo as usize, target as u8, queued, outcome as u32);
    outcome
}

/// In place of `tex_mip_request_eligible_q(class, slot, job, target,
/// force)`: the fifth argument is on the stack and is passed on there;
/// the result is al.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_eligible(class: u64, slot: u64, job: u64, target: u64, force: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64, u64, u64, u64) -> u64 = unsafe { mip_original(1) };
    let result = original(class, slot, job, target, force);
    kn_hle::texevents::mips::eligible(
        class as u32,
        slot as u16,
        job as usize,
        target as u8,
        force as u8 != 0,
        result as u8 != 0,
    );
    result
}

/// In place of `tex_stream_budget_lower_caps(&saved, shortfall, lo, hi)`.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_lower_caps(saved: u64, shortfall: u64, lo: u64, hi: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(2) };
    let read = || {
        if saved == 0 {
            return 0;
        }
        // SAFETY: the title's i64 the function adds to, alive through its call.
        unsafe { (saved as *const i64).read_unaligned() }
    };
    let before = read();
    let result = original(saved, shortfall, lo, hi);
    kn_hle::texevents::mips::lowered(shortfall as i64, read().wrapping_sub(before));
    result
}

/// In place of `tex_stream_records_expire_q(map)`: the thread marked while
/// it runs.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_expire(map: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(3) };
    kn_hle::texevents::mips::expiring(true);
    let result = original(map);
    kn_hle::texevents::mips::expiring(false);
    result
}

/// In place of `tex_stream_handle_release(&handle)`: a live handle counted
/// before the call (which clears it).
#[cfg(feature = "diagnostics")]
extern "system" fn mip_release(handle: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(4) };
    // SAFETY: the title's handle dword, alive through its own call.
    if handle != 0 && unsafe { (handle as *const u32).read_unaligned() } & 0x1FFF_FFFF != 0 {
        kn_hle::texevents::mips::released();
    }
    original(handle)
}

/// In place of `tex_stream_record_init_q`: seven arguments, the last three
/// on the stack (the sixth a float, passed on by its bits).
#[cfg(feature = "diagnostics")]
extern "system" fn mip_record_init(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 = unsafe { mip_original(5) };
    kn_hle::texevents::mips::record_made();
    original(a, b, c, d, e, f, g)
}

/// In place of `tex_stream_owner_set_band(owner, band)`: the owner's band
/// (+13 bits 4-6) read before the call.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_set_band(owner: u64, band: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64) -> u64 = unsafe { mip_original(6) };
    // SAFETY: the title's owner, alive through its own call.
    let old = if owner != 0 { (unsafe { (owner as *const u8).add(13).read() } >> 4) & 7 } else { 4 };
    kn_hle::texevents::mips::band_set(old, band as u8);
    original(owner, band)
}

/// Diagnostics builds: detours mip streaming's decisions and the stream
/// records' life in the image at `base`, if it is a build we have them
/// for, for the counts that follow each mip slot and the stream memory's
/// state (`kn_gpu::texevents::mips`). Call before the title runs.
#[cfg(feature = "diagnostics")]
pub fn mip_counts(blake3_hex: &str, base: usize) {
    let Some(m) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.mip_counts) else {
        tracing::debug!("hook: none for this build (mip counts): mip slots are not followed");
        return;
    };
    kn_hle::texevents::mips::hooked(kn_hle::texevents::mips::Globals {
        slots: base + m.slots,
        classes: base + m.classes,
        limits: base + m.limits,
        starved: base + m.starved,
        pressure: base + m.pressure,
        reserve: base + m.reserve,
        used: base + m.used,
        budget: base + m.budget,
        step: base + m.step,
        view: base + m.view,
        scales: base + m.scales,
        mip_bias: base + m.mip_bias,
        motion: base + m.motion,
    });
    let detours: [(&str, &kn_game::hooks::Function, usize); 7] = [
        ("tex_mip_job_add_entry_q", &m.add_entry, mip_add_entry as *const () as usize),
        ("tex_mip_request_eligible_q", &m.eligible, mip_eligible as *const () as usize),
        ("tex_stream_budget_lower_caps", &m.lower_caps, mip_lower_caps as *const () as usize),
        ("tex_stream_records_expire_q", &m.expire, mip_expire as *const () as usize),
        ("tex_stream_handle_release", &m.release, mip_release as *const () as usize),
        ("tex_stream_record_init_q", &m.record_init, mip_record_init as *const () as usize),
        ("tex_stream_owner_set_band", &m.set_band, mip_set_band as *const () as usize),
    ];
    for (i, (name, f, hook)) in detours.into_iter().enumerate() {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &MIP_COUNTS[i]) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (mip counts)", f.rva),
            Err(e) => tracing::debug!("hook: {name} at title+{:#x} not placed: {e} (mip counts)", f.rva),
        }
    }
}

/// `tex_bink_writeback_frame_planes` as it was, and where its player's
/// fields are (`kn_game::hooks::VideoPlanes`).
static WRITEBACK: AtomicUsize = AtomicUsize::new(0);
static VIDEO_FIELDS: [AtomicUsize; 9] = [const { AtomicUsize::new(0) }; 9];

/// In place of `tex_bink_writeback_frame_planes(player)`: the function
/// itself (it only writes cache lines back), then, as it decides, the
/// present planes of the set just decoded are told to the texture events
/// (`kn_gpu::texevents::video_written`) with their window-A pointers,
/// or why it did nothing. Wrapped: one argument in rcx, nothing read above
/// its return address; the other argument registers are passed on as they
/// come and `rax` is passed back.
extern "system" fn planes_written_back(player: u64, b: u64, c: u64, d: u64) -> u64 {
    use kn_hle::texevents::VideoSkip;
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WRITEBACK.load(Ordering::Acquire)) };
    let result = original(player, b, c, d);
    let field = |i: usize| VIDEO_FIELDS[i].load(Ordering::Relaxed);
    let [no_textures_at, state_at, playing, set_at, sets_at, set_stride, plane_stride, sets, planes] =
        std::array::from_fn(field);
    let p = player as *const u8;
    if p.is_null() {
        return result;
    }
    // SAFETY: the player the title passed, alive through its own call; the
    // offsets are the build's (`VideoPlanes`).
    let (no_textures, state) = unsafe { (p.add(no_textures_at).read(), p.add(state_at).read()) };
    if no_textures != 0 {
        kn_hle::texevents::video_skipped(VideoSkip::NoTextures);
        return result;
    }
    if usize::from(state) != playing {
        kn_hle::texevents::video_skipped(VideoSkip::NotPlaying);
        return result;
    }
    // SAFETY: as above.
    let set = unsafe { p.add(set_at).cast::<u32>().read_unaligned() };
    if set as usize >= sets {
        kn_hle::texevents::video_skipped(VideoSkip::SetIndex);
        return result;
    }
    let mut present = Vec::with_capacity(planes);
    for plane in 0..planes {
        // SAFETY: as above: the set's planes, 16 bytes each.
        let (buffer, allocate) = unsafe {
            let at = p.add(sets_at + set_stride * set as usize + plane_stride * plane);
            (at.cast::<u64>().read_unaligned(), at.add(8).cast::<u32>().read_unaligned())
        };
        if allocate != 0 && buffer != 0 {
            present.push((plane as u32, buffer as usize));
        }
    }
    kn_hle::texevents::video_written(pager_windows(), player as usize, set, &present);
    result
}

/// Detours the video player's write-back of a decoded frame's planes in
/// the image at `base`, if it is a build we have it for and the pager's
/// windows are known (`streamed_final` placed its detours: the plane
/// pointers are window-A addresses): each plane of the set just decoded
/// goes up whole into the host textures at its window-B address
/// (`kn_gpu::texevents`). Call after `streamed_final`, before the
/// title runs.
pub fn video_planes(blake3_hex: &str, base: usize) {
    let Some(v) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.video_planes) else {
        tracing::warn!("hook: none for this build (video planes): video planes get no statement of their write-back (texture events)");
        return;
    };
    if WINDOW_GLOBALS[0].load(Ordering::Relaxed) == 0 {
        tracing::warn!(
            "hook: tex_bink_writeback_frame_planes not placed: the pager's windows are not known; video \
             planes get no statement of their write-back (texture events)"
        );
        return;
    }
    let fields = [
        v.no_textures_at,
        v.state_at,
        usize::from(v.playing),
        v.set_at,
        v.sets_at,
        v.set_stride,
        v.plane_stride,
        v.sets as usize,
        v.planes as usize,
    ];
    for (slot, value) in VIDEO_FIELDS.iter().zip(fields) {
        slot.store(value, Ordering::Relaxed);
    }
    let f = &v.writeback;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe {
        kn_loader::detour(base + f.rva, f.entry, f.rip_relative, planes_written_back as *const () as usize, &WRITEBACK)
    } {
        Ok(()) => tracing::debug!("hook: tex_bink_writeback_frame_planes at title+{:#x} (texture events)", f.rva),
        Err(e) => tracing::warn!(
            "hook: tex_bink_writeback_frame_planes at title+{:#x} not placed: {e}; video planes get no \
             statement of their write-back (texture events)",
            f.rva
        ),
    }
}

/// TEMPORARY (phone audio): `aud_speech_line_play_q` and the two speech
/// prepares as they were.
#[cfg(feature = "diagnostics")]
static LINE_PLAY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static PREPARE_SOUND: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static PREPARE_WITH_DSP: AtomicUsize = AtomicUsize::new(0);

/// A title string of at most 96 bytes, or `-` for a null pointer.
#[cfg(feature = "diagnostics")]
fn title_str(at: usize) -> String {
    if at == 0 {
        return "-".into();
    }
    // SAFETY: a string the title reads in the same function.
    let bytes = (0..96).map(|i| unsafe { ((at + i) as *const u8).read() }).take_while(|&b| b != 0);
    String::from_utf8_lossy(&bytes.collect::<Vec<_>>()).into_owned()
}

/// In place of `aud_speech_line_play_q(line, params)`: the function, and a
/// line naming the line, its volume type and route, the player index the
/// route set, the result and the speech sound and owner it made, which the
/// prepare lines name.
#[cfg(feature = "diagnostics")]
extern "system" fn speech_line_play(line: usize, params: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { std::mem::transmute(LINE_PLAY.load(Ordering::Acquire)) };
    // SAFETY: the title's line and its sound parameters, which the function reads.
    let ((context, other, kind), route, player) = unsafe {
        let desc = ((line + 48) as *const usize).read();
        let names = if desc == 0 {
            ("-".to_string(), "-".to_string(), u32::MAX)
        } else {
            (
                title_str((desc as *const usize).read()),
                title_str(((desc + 8) as *const usize).read()),
                ((desc + 16) as *const u32).read(),
            )
        };
        (names, ((params + 96) as *const u32).read(), ((params + 404) as *const u8).read())
    };
    let result = original(line, params);
    // SAFETY: as above; the sound the function stored, live unless its state is 6.
    let (sound, owner) = unsafe {
        let sound = ((line + 24) as *const usize).read();
        let live = sound != 0 && ((sound + 532) as *const u32).read() != 6;
        (sound, if live { ((sound + 456) as *const usize).read() } else { 0 })
    };
    tracing::debug!(
        %context,
        %other,
        volume_type = kind,
        route = format_args!("{route:#010x}"),
        player,
        played = result as u8,
        sound = format_args!("{sound:#x}"),
        owner = format_args!("{owner:#x}"),
        "speech line"
    );
    result
}

/// The last result each speech owner's prepare gave, by function.
#[cfg(feature = "diagnostics")]
fn speech_prepared(which: &'static str, owner: usize, slot: usize, result: u32) {
    static LAST: std::sync::Mutex<Option<std::collections::HashMap<(&'static str, usize), u32>>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let before = last.get_or_insert_with(Default::default).insert((which, owner), result);
    if before != Some(result) {
        tracing::debug!(
            owner = format_args!("{owner:#x}"),
            slot = format_args!("{slot:#x}"),
            before = ?before,
            result,
            "speech {which}: result changed (0 ready, 1 pending, 2 failed)"
        );
    }
}

#[cfg(feature = "diagnostics")]
extern "system" fn speech_prepare_sound(owner: usize, slot: usize, a3: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(PREPARE_SOUND.load(Ordering::Acquire)) };
    let result = original(owner, slot, a3);
    speech_prepared("prepare", owner, slot, result as u32);
    result
}

#[cfg(feature = "diagnostics")]
extern "system" fn speech_prepare_with_dsp(owner: usize, slot: usize, a3: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(PREPARE_WITH_DSP.load(Ordering::Acquire)) };
    let result = original(owner, slot, a3);
    speech_prepared("prepare with DSP presets", owner, slot, result as u32);
    result
}

/// TEMPORARY (phone audio): detours the title's speech line play and its
/// speech prepares, in a diagnostics build, to log what each line does.
/// Call before the title runs.
#[cfg(feature = "diagnostics")]
pub fn speech(blake3_hex: &str, base: usize) {
    let Some(s) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.speech) else {
        tracing::warn!("hook: none for this build (speech): no speech lines are logged");
        return;
    };
    let hooks: [(&str, kn_game::hooks::Function, usize, &AtomicUsize); 3] = [
        ("aud_speech_line_play_q", s.line_play, speech_line_play as *const () as usize, &LINE_PLAY),
        ("aud_speech_prepare_sound_q", s.prepare_sound, speech_prepare_sound as *const () as usize, &PREPARE_SOUND),
        ("aud_speech_prepare_with_dsp_q", s.prepare_with_dsp, speech_prepare_with_dsp as *const () as usize, &PREPARE_WITH_DSP),
    ];
    for (name, f, hook, original) in hooks {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { kn_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (speech lines)", f.rva),
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e} (speech lines)", f.rva),
        }
    }
}
