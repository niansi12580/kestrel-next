//! Desktop compatibility for the bundled Bink player. Keep the title's
//! decoder, frame buffers, audio, timing and presentation. Complete each
//! async frame request on its caller instead of sending work to Bink's
//! background decoder. No seeking, changing movie state, or skipping video.
//!
//! This mitigates one possible lifetime race. A crash *in* the movie DLL
//! does not by itself establish the cause. Enable only for the known pair
//! of images and allow an explicit opt-out for comparison.
use kn_loader::{ImportResolver, LoadedImage, Provenance, Resolution};
use kn_pe::{ImportModule, ImportSymbol};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

const TITLE: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const BINK: &str = "cb71456919aada87fddafc44a27b8733aa827de4da58516e9381323ef70da331";
const DLL: &str = "Bink2Scarlett.dll";
const DO: &str = "BinkDoFrame";
const SUBMIT: &str = "BinkDoFrameAsyncMulti";
const WAIT: &str = "BinkDoFrameAsyncWait";
const CLOSE: &str = "BinkClose";

type Movie = *mut c_void;
type Decode = unsafe extern "system" fn(Movie) -> i32;
type Wait = unsafe extern "system" fn(Movie, i32) -> i32;
type Close = unsafe extern "system" fn(Movie);

#[derive(Default)]
struct Frame {
    decoder: Option<ThreadId>,
    closing: bool,
    deferred_close: bool,
}

struct Player {
    decode: Decode,
    wait: Wait,
    close: Close,
    // A handle is tracked only after its first synchronous submission,
    // until Close. Never hold this lock through a call to the DLL.
    frames: Mutex<HashMap<usize, Frame>>,
    done: Condvar,
    completed: AtomicU64,
}

impl Player {
    fn new(decode: Decode, wait: Wait, close: Close) -> Self {
        Self {
            decode,
            wait,
            close,
            frames: Mutex::default(),
            done: Condvar::new(),
            completed: AtomicU64::new(0),
        }
    }

    fn frames(&self) -> std::sync::MutexGuard<'_, HashMap<usize, Frame>> {
        self.frames.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn submit(&self, movie: Movie) -> i32 {
        if movie.is_null() {
            return 0;
        }
        let key = movie as usize;
        {
            let mut frames = self.frames();
            let state = frames.entry(key).or_default();
            if state.decoder.is_some() || state.closing {
                return 0;
            }
            state.decoder = Some(thread::current().id());
        }
        let start = Instant::now();
        // SAFETY: original opaque handle from this title. Close is
        // serialized with this decode. The native DoFrame result concerns
        // presentation/skipping, not whether the async request was accepted.
        let status = unsafe { (self.decode)(movie) };
        let elapsed = start.elapsed().as_micros() as u64;
        let deferred = {
            let mut frames = self.frames();
            let Some(state) = frames.get_mut(&key) else {
                return 0;
            };
            state.decoder = None;
            state.deferred_close
        };
        self.done.notify_all();
        if deferred {
            self.finish_close(movie);
        }
        let count = self.completed.fetch_add(1, Ordering::Relaxed) + 1;
        if count == 1 || count.is_multiple_of(1800) {
            tracing::info!(
                frames = count,
                last_us = elapsed,
                status,
                "video: synchronous Bink frame completed"
            );
        }
        1
    }

    fn wait(&self, movie: Movie, us: i32) -> i32 {
        if movie.is_null() {
            return 0;
        }
        let key = movie as usize;
        let frames = self.frames();
        let Some(state) = frames.get(&key) else {
            drop(frames);
            // SAFETY: no converted request for this movie. Preserve
            // native waits, including their exact timeout.
            return unsafe { (self.wait)(movie, us) };
        };
        if state.decoder.is_none() {
            return 1;
        }
        if us == 0 || state.decoder == Some(thread::current().id()) {
            return 0;
        }
        // Usually Wait follows Submit on the same thread. A real
        // concurrent waiter must not see the frame before decode returns.
        let pending =
            |m: &mut HashMap<usize, Frame>| m.get(&key).is_some_and(|v| v.decoder.is_some());
        if us < 0 {
            drop(
                self.done
                    .wait_while(frames, pending)
                    .unwrap_or_else(|e| e.into_inner()),
            );
            1
        } else {
            let (mut guard, _) = self
                .done
                .wait_timeout_while(frames, Duration::from_micros(us as u64), pending)
                .unwrap_or_else(|e| e.into_inner());
            i32::from(!pending(&mut guard))
        }
    }

    fn close(&self, movie: Movie) {
        if movie.is_null() {
            return;
        }
        let key = movie as usize;
        {
            let mut frames = self.frames();
            let state = frames.entry(key).or_default();
            if state.closing {
                return;
            }
            state.closing = true;
            if state.decoder == Some(thread::current().id()) {
                // A callback from the decoder may not wait for itself.
                state.deferred_close = true;
                return;
            }
            drop(
                self.done
                    .wait_while(frames, |m| m.get(&key).is_some_and(|v| v.decoder.is_some()))
                    .unwrap_or_else(|e| e.into_inner()),
            );
        }
        self.finish_close(movie);
    }

    fn finish_close(&self, movie: Movie) {
        // SAFETY: the holder of closing is the only closer, and the
        // synchronous decode, if any, has returned.
        unsafe { (self.close)(movie) };
        self.frames().remove(&(movie as usize));
    }
}

static PLAYER: OnceLock<Player> = OnceLock::new();

// The two thread-selection arguments are unused by synchronous playback.
extern "system" fn submit(movie: Movie, _threads: *const u32, _count: u32) -> i32 {
    PLAYER.get().map_or(0, |p| p.submit(movie))
}
extern "system" fn wait(movie: Movie, us: i32) -> i32 {
    PLAYER.get().map_or(0, |p| p.wait(movie, us))
}
extern "system" fn close(movie: Movie) {
    if let Some(p) = PLAYER.get() {
        p.close(movie);
    }
}

fn enabled(title: &str, library: &str, vr: bool, mode: Option<&str>) -> bool {
    !vr && title == TITLE && library == BINK && matches!(mode.map(str::trim), None | Some("1"))
}

/// Require exactly one import of each contract member, from the title
/// DLL, and no second async submission path. Never bind just half a pair.
fn contract<'a>(
    modules: impl Iterator<Item = &'a ImportModule>,
    inner: &dyn ImportResolver,
) -> Option<[usize; 4]> {
    let mut result = [0usize; 4];
    for module in modules.filter(|m| m.dll.eq_ignore_ascii_case(DLL)) {
        for entry in &module.entries {
            let ImportSymbol::Name { name, .. } = &entry.symbol else {
                return None;
            };
            if name.starts_with("BinkDoFrameAsync") && name != SUBMIT && name != WAIT {
                return None;
            }
            let Some(i) = [DO, SUBMIT, WAIT, CLOSE]
                .iter()
                .position(|&wanted| wanted == name)
            else {
                continue;
            };
            let Resolution::Found {
                address,
                provenance: Provenance::Title,
            } = inner.resolve(&module.dll, &entry.symbol)
            else {
                return None;
            };
            if result[i] != 0 || result.contains(&address) {
                return None;
            }
            result[i] = address;
        }
    }
    (!result.contains(&0)).then_some(result)
}

pub(crate) struct VideoImports<'a> {
    inner: &'a dyn ImportResolver,
    active: bool,
}

impl<'a> VideoImports<'a> {
    pub(crate) fn new(
        inner: &'a dyn ImportResolver,
        main: &LoadedImage,
        dlls: &[(String, LoadedImage)],
        vr: bool,
    ) -> Self {
        let mut out = Self {
            inner,
            active: false,
        };
        let Some((_, library)) = dlls.iter().find(|(name, _)| name.eq_ignore_ascii_case(DLL))
        else {
            return out;
        };
        let mode = std::env::var("KN_BINK_SYNC").ok();
        if !enabled(
            main.original_hash().to_hex().as_str(),
            library.original_hash().to_hex().as_str(),
            vr,
            mode.as_deref(),
        ) {
            tracing::info!(vr, "video: native Bink scheduling");
            return out;
        }
        let info = main.info();
        let Some([decode, _, wait, close]) =
            contract(info.imports.iter().chain(&info.delay_imports), inner)
        else {
            tracing::warn!("video: incomplete Bink interface; keeping native scheduling");
            return out;
        };
        // SAFETY: exact title and library hashes, all four named exports
        // resolved from the title's own DLL, kept mapped for this run.
        // These ABIs are those of DoFrame, AsyncWait and Close on Win64.
        let player = unsafe {
            Player::new(
                std::mem::transmute::<usize, Decode>(decode),
                std::mem::transmute::<usize, Wait>(wait),
                std::mem::transmute::<usize, Close>(close),
            )
        };
        if PLAYER.set(player).is_ok() {
            out.active = true;
            tracing::info!("video: synchronous Bink interface bound; movies enabled");
        } else {
            tracing::warn!("video: duplicate player; keeping native scheduling");
        }
        out
    }
}

impl ImportResolver for VideoImports<'_> {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        let found = self.inner.resolve(dll, symbol);
        if !self.active || !dll.eq_ignore_ascii_case(DLL) {
            return found;
        }
        let (
            Resolution::Found {
                provenance: Provenance::Title,
                ..
            },
            ImportSymbol::Name { name, .. },
        ) = (found, symbol)
        else {
            return found;
        };
        let address = match name.as_str() {
            SUBMIT => submit as *const () as usize,
            WAIT => wait as *const () as usize,
            CLOSE => close as *const () as usize,
            _ => return found,
        };
        Resolution::Found {
            address,
            provenance: Provenance::Hle,
        }
    }
}

#[cfg(test)]
mod tests;
