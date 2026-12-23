//! Pure host tests: no DLLs, real movies or user files.
use super::*;
use kn_pe::ImportEntry;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize};
use std::sync::{Arc, Barrier};
use std::time::Duration;

#[derive(Default)]
struct Clip {
    frames: AtomicUsize,
    closed: AtomicUsize,
    last_us: AtomicI32,
    touched_after_close: AtomicBool,
    gate: Option<(Barrier, Barrier)>,
}

impl Clip {
    fn handle(&self) -> Movie {
        std::ptr::from_ref(self).cast_mut().cast()
    }
}

unsafe extern "system" fn fake_decode(movie: Movie) -> i32 {
    // SAFETY: each test keeps Clip alive until all simulated calls return.
    let c = unsafe { &*movie.cast::<Clip>() };
    if let Some((enter, exit)) = &c.gate {
        enter.wait();
        exit.wait();
    }
    if c.closed.load(Ordering::SeqCst) != 0 {
        c.touched_after_close.store(true, Ordering::SeqCst);
    }
    // The synchronous API can report either a skipped or a visible frame.
    (c.frames.fetch_add(1, Ordering::SeqCst) & 1) as i32
}
unsafe extern "system" fn fake_wait(movie: Movie, us: i32) -> i32 {
    // SAFETY: live Clip from this test.
    let c = unsafe { &*movie.cast::<Clip>() };
    c.last_us.store(us, Ordering::SeqCst);
    7
}
unsafe extern "system" fn fake_close(movie: Movie) {
    // SAFETY: live Clip from this test.
    unsafe { &*movie.cast::<Clip>() }
        .closed
        .fetch_add(1, Ordering::SeqCst);
}
fn player() -> Player {
    Player::new(fake_decode, fake_wait, fake_close)
}

#[test]
fn only_this_desktop_pair_can_use_sync_and_native_is_a_per_run_escape() {
    assert!(enabled(TITLE, BINK, false, None));
    assert!(enabled(TITLE, BINK, false, Some("1")));
    assert!(!enabled(TITLE, BINK, true, None));
    assert!(!enabled(&TITLE[..16], BINK, false, None));
    assert!(!enabled(TITLE, &BINK[..16], false, None));
    for mode in ["0", "", "2", "garbage"] {
        assert!(!enabled(TITLE, BINK, false, Some(mode)));
    }
}

#[test]
fn native_waits_are_preserved_and_no_movie_is_skipped_or_decoded_twice() {
    let p = player();
    let clip = Clip::default();
    let m = clip.handle();
    assert_eq!(p.wait(m, 2089), 7);
    assert_eq!(clip.last_us.load(Ordering::Relaxed), 2089);
    for n in 1..=450 {
        assert_eq!(p.submit(m), 1);
        for timeout in [0, 50, -1] {
            assert_eq!(p.wait(m, timeout), 1);
        }
        assert_eq!(clip.frames.load(Ordering::Relaxed), n);
    }
    assert_eq!(clip.last_us.load(Ordering::Relaxed), 2089);
    p.close(m);
    assert_eq!(clip.closed.load(Ordering::Relaxed), 1);
    assert!(p.frames().is_empty());
    // A new movie with the same opaque value has no ready frame.
    assert_eq!(p.wait(m, -7), 7);
    assert_eq!(clip.last_us.load(Ordering::Relaxed), -7);
    assert_eq!(p.completed.load(Ordering::Relaxed), 450);
}

#[test]
fn null_requests_do_nothing_and_ordinary_close_is_forwarded() {
    let p = player();
    assert_eq!(p.submit(std::ptr::null_mut()), 0);
    assert_eq!(p.wait(std::ptr::null_mut(), -1), 0);
    p.close(std::ptr::null_mut());
    assert!(p.frames().is_empty());
    let native = Clip::default();
    p.close(native.handle());
    assert_eq!(native.closed.load(Ordering::Relaxed), 1);
    assert!(p.frames().is_empty());
}

#[test]
fn in_flight_frame_cannot_be_closed_or_reported_ready_but_other_movies_run() {
    let p = Arc::new(player());
    let a = Arc::new(Clip {
        gate: Some((Barrier::new(2), Barrier::new(2))),
        ..Clip::default()
    });
    let b = Clip::default();
    let worker = {
        let p = p.clone();
        let a = a.clone();
        thread::spawn(move || p.submit(a.handle()))
    };
    let gate = a.gate.as_ref().unwrap();
    gate.0.wait();
    assert_eq!(p.wait(a.handle(), 0), 0);
    assert_eq!(p.wait(a.handle(), 1200), 0);
    assert_eq!(p.submit(a.handle()), 0);
    assert_eq!(p.submit(b.handle()), 1);
    assert_eq!(p.wait(b.handle(), -1), 1);
    p.close(b.handle());
    let close_thread = {
        let p = p.clone();
        let a = a.clone();
        thread::spawn(move || p.close(a.handle()))
    };
    let until = Instant::now() + Duration::from_secs(4);
    while !p.frames().get(&(a.handle() as usize)).unwrap().closing {
        assert!(Instant::now() < until);
        thread::yield_now();
    }
    assert_eq!(p.wait(a.handle(), 0), 0);
    assert_eq!(a.closed.load(Ordering::Relaxed), 0);
    gate.1.wait();
    assert_eq!(worker.join().unwrap(), 1);
    close_thread.join().unwrap();
    assert!(!a.touched_after_close.load(Ordering::Relaxed));
    assert_eq!(a.closed.load(Ordering::Relaxed), 1);
    assert_eq!(p.completed.load(Ordering::Relaxed), 2);
    assert!(p.frames().is_empty());
}

#[test]
fn waiting_on_a_concurrent_decode_observes_the_completed_frame() {
    let p = player();
    let movie = Clip {
        gate: Some((Barrier::new(2), Barrier::new(2))),
        ..Clip::default()
    };
    thread::scope(|s| {
        let decode = s.spawn(|| p.submit(movie.handle()));
        let gate = movie.gate.as_ref().unwrap();
        gate.0.wait();
        let waiter = s.spawn(|| {
            assert_eq!(p.wait(movie.handle(), -1), 1);
            assert_eq!(movie.frames.load(Ordering::SeqCst), 1);
        });
        gate.1.wait();
        assert_eq!(decode.join().unwrap(), 1);
        waiter.join().unwrap();
    });
    p.close(movie.handle());
}

#[test]
fn simultaneous_tv_streams_release_all_bookkeeping() {
    let p = player();
    thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for _ in 0..128 {
                    let c = Clip::default();
                    for _ in 0..32 {
                        assert_eq!(p.submit(c.handle()), 1);
                        assert_eq!(p.wait(c.handle(), 0), 1);
                    }
                    p.close(c.handle());
                    assert_eq!(c.closed.load(Ordering::SeqCst), 1);
                    assert_eq!(c.frames.load(Ordering::SeqCst), 32);
                }
            });
        }
    });
    assert_eq!(p.completed.load(Ordering::Relaxed), 32768);
    assert!(p.frames().is_empty());
}

struct Stub {
    wait: Resolution,
}
const fn found(address: usize) -> Resolution {
    Resolution::Found {
        address,
        provenance: Provenance::Title,
    }
}
impl ImportResolver for Stub {
    fn resolve(&self, _: &str, s: &ImportSymbol) -> Resolution {
        match s {
            ImportSymbol::Name { name, .. } => match name.as_str() {
                DO => found(1),
                SUBMIT => found(2),
                WAIT => self.wait,
                CLOSE => found(4),
                _ => found(5),
            },
            _ => Resolution::Missing,
        }
    }
}
fn symbol(name: &str) -> ImportSymbol {
    ImportSymbol::Name {
        hint: 0,
        name: name.to_string(),
    }
}
fn module(names: &[&str]) -> ImportModule {
    ImportModule {
        dll: DLL.to_ascii_uppercase(),
        entries: names
            .iter()
            .map(|n| ImportEntry {
                symbol: symbol(n),
                iat_slot_rva: 0,
            })
            .collect(),
    }
}

#[test]
fn contract_refuses_incomplete_mixed_or_foreign_interfaces() {
    let stub = Stub { wait: found(3) };
    let normal = module(&[DO, SUBMIT, WAIT, "BinkNextFrame", CLOSE]);
    assert_eq!(contract([&normal].into_iter(), &stub), Some([1, 2, 3, 4]));
    for names in [
        &[SUBMIT, WAIT, CLOSE][..],
        &[DO, SUBMIT, CLOSE],
        &[DO, SUBMIT, WAIT],
        &[DO, WAIT, CLOSE],
        &[DO, WAIT, CLOSE, SUBMIT, WAIT],
        &[DO, SUBMIT, WAIT, CLOSE, "BinkDoFrameAsync"],
    ] {
        assert!(contract([&module(names)].into_iter(), &stub).is_none());
    }
    for wait in [
        Resolution::Missing,
        found(0),
        found(1),
        Resolution::Found {
            address: 3,
            provenance: Provenance::Host,
        },
    ] {
        assert!(contract([&normal].into_iter(), &Stub { wait }).is_none());
    }
    let mut ordinal = normal.clone();
    ordinal.entries.push(ImportEntry {
        symbol: ImportSymbol::Ordinal(11),
        iat_slot_rva: 0,
    });
    assert!(contract([&ordinal].into_iter(), &stub).is_none());
    let foreign = ImportModule {
        dll: "Other.dll".to_string(),
        ..normal
    };
    assert!(contract([&foreign].into_iter(), &stub).is_none());
}

#[test]
fn only_submit_wait_close_change_and_unchanged_routes_are_bit_exact() {
    let inner = Stub { wait: found(3) };
    let normal = VideoImports {
        inner: &inner,
        active: true,
    };
    let native = VideoImports {
        inner: &inner,
        active: false,
    };
    for name in [
        DO,
        SUBMIT,
        WAIT,
        CLOSE,
        "BinkWait",
        "BinkShouldSkip",
        "BinkNextFrame",
        "BinkOpenWithOptions",
        "BinkGoto",
        "BinkPause",
        "BinkStartAsyncThread",
        "BinkSetSoundSystem",
    ] {
        let id = symbol(name);
        let old = inner.resolve(DLL, &id);
        assert_eq!(native.resolve(DLL, &id), old);
        assert_eq!(normal.resolve("Bink2Win64.dll", &id), old);
        let converted = normal.resolve(&DLL.to_ascii_lowercase(), &id);
        if matches!(name, SUBMIT | WAIT | CLOSE) {
            assert!(matches!(
                converted,
                Resolution::Found {
                    provenance: Provenance::Hle,
                    ..
                }
            ));
        } else {
            assert_eq!(converted, old);
        }
    }
    let unknown = ImportSymbol::Ordinal(90);
    assert_eq!(normal.resolve(DLL, &unknown), Resolution::Missing);
    let host = Resolution::Found {
        address: 11,
        provenance: Provenance::Host,
    };
    assert_eq!(
        VideoImports {
            inner: &Stub { wait: host },
            active: true
        }
        .resolve(DLL, &symbol(WAIT)),
        host
    );
}

#[test]
fn win64_call_boundary_uses_the_sync_decoder_and_the_original_close() {
    assert!(PLAYER.set(player()).is_ok());
    let clip = Clip::default();
    let m = clip.handle();
    let stub = Stub { wait: found(3) };
    let resolver = VideoImports {
        inner: &stub,
        active: true,
    };
    let address = |name: &str| match resolver.resolve(DLL, &symbol(name)) {
        Resolution::Found {
            address,
            provenance: Provenance::Hle,
        } => address,
        _ => panic!("wrapper missing"),
    };
    type Submit = extern "system" fn(Movie, *const u32, u32) -> i32;
    // SAFETY: these are the three typed wrappers defined in this module,
    // with the test double permanently installed for this test process.
    let (start, poll, stop) = unsafe {
        (
            std::mem::transmute::<usize, Submit>(address(SUBMIT)),
            std::mem::transmute::<usize, extern "system" fn(Movie, i32) -> i32>(address(WAIT)),
            std::mem::transmute::<usize, extern "system" fn(Movie)>(address(CLOSE)),
        )
    };
    let workers = [2u32, 4];
    for _ in 0..120 {
        assert_eq!(start(m, workers.as_ptr(), workers.len() as u32), 1);
        assert_eq!(poll(m, -1), 1);
    }
    stop(m);
    assert_eq!(clip.frames.load(Ordering::SeqCst), 120);
    assert_eq!(clip.closed.load(Ordering::SeqCst), 1);
    assert!(PLAYER.get().unwrap().frames().is_empty());
}

#[test]
fn a_decoder_callback_cannot_wait_on_itself_or_free_its_own_buffers() {
    struct Callback {
        player: Player,
        closed: AtomicUsize,
        poll: AtomicI32,
        closed_early: AtomicBool,
    }
    unsafe extern "system" fn nested(movie: Movie) -> i32 {
        // SAFETY: the test passes a pointer to its live callback object.
        let c = unsafe { &*movie.cast::<Callback>() };
        c.poll.store(c.player.wait(movie, -1), Ordering::SeqCst);
        c.player.close(movie);
        c.player.close(movie);
        c.closed_early
            .store(c.closed.load(Ordering::SeqCst) != 0, Ordering::SeqCst);
        0
    }
    unsafe extern "system" fn end(movie: Movie) {
        // SAFETY: live callback object, as in nested.
        unsafe { &*movie.cast::<Callback>() }
            .closed
            .fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "system" fn unexpected(_: Movie, _: i32) -> i32 {
        42
    }
    let callback = Callback {
        player: Player::new(nested, unexpected, end),
        closed: AtomicUsize::new(0),
        poll: AtomicI32::new(-1),
        closed_early: AtomicBool::new(false),
    };
    assert_eq!(
        callback
            .player
            .submit(std::ptr::from_ref(&callback).cast_mut().cast()),
        1
    );
    assert_eq!(callback.poll.load(Ordering::Relaxed), 0);
    assert!(!callback.closed_early.load(Ordering::Relaxed));
    assert_eq!(callback.closed.load(Ordering::Relaxed), 1);
    assert!(callback.player.frames().is_empty());
}
