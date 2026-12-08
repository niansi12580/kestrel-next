//! More recording threads than the title's build has: eight when `>= 12`
//! logical processors are available to Title + `subrender` (including 6-core /
//! 12-thread SMT `CCD0`), six when `8..12`, or five (the title's own) below `8`,
//! or what `KN_SUBRENDER_WORKERS` asks (6 to 8; 5 leaves the title as it is).
//!
//! The title records its parallel render phases on five threads, a count
//! compiled into it: its per-thread data are static arrays of five (by the
//! index byte in the thread's TLS block) or six (by index + flag, the
//! render thread first), addressed from some four thousand instructions,
//! and a setter called off those threads changes all six elements with
//! code written out six times. What is done about each, before the title
//! runs (the arrays first, the count last):
//!
//! 1. Every such array is moved to memory near the image with room behind
//!    it, and every instruction that addresses it is aimed there
//!    (`kn_loader::move_data`, which finds them itself and refuses on
//!    a count the build's table does not give). The first elements stay as
//!    they are laid out, so the title's code for its own five is unchanged.
//! 2. An added thread gets an index byte the build never used
//!    (`kn_game::subrender`, `added`), so its elements lie in that
//!    room, and the title's indexed code serves it as written.
//! 3. The setters that change "all six" are detoured to a thunk that runs
//!    each again for every added element (`kn_loader`, `replay`), from
//!    the first start of the recording threads on.
//! 4. What the title counts or encodes by thread: the count itself, the
//!    index byte a thread is given, the waiter's tag in a task's budget
//!    word (the thread's number, so it stays in four bits), the ranks that
//!    have a page reservation, and the mask of slots its contexts take in
//!    the textures' state records (a byte: eight threads at most). A record
//!    has two pointers for each of five such slots; an added thread's are
//!    kept here, by the record's address (`track_cell`).
//! 5. Arrays inside objects (the particle manager's, the async queue's
//!    events, the render-phase objects' viewports): the object is made
//!    longer and the added elements lie behind its end, or the array is
//!    used at its end. Where the title builds or rewrites an array element
//!    by element, with code written out for five, the added elements are
//!    done right after its last (`kn_loader::call_after`): the same
//!    call, or a copy of the last element where the title makes them alike.
//!
//! Async compute is turned off by the title's own switch: each recording
//! thread would have a second context for it, and the title has twelve
//! track slots for all its contexts (the render thread's and five threads'
//! two each are eleven).
//!
//! After the arrays are moved, a step that fails leaves the title's count
//! at five: the moved arrays alone change nothing it does.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use kn_game::subrender::{Act, By, Fill, Subrender, Table};

/// The build's recording threads, and the elements it has by slot.
const BUILT: usize = 5;

struct Live {
    table: &'static Subrender,
    base: usize,
    /// Where each of the table's arrays is now.
    homes: Vec<usize>,
    /// The index bytes of the threads added.
    added: &'static [u8],
}

static LIVE: OnceLock<Live> = OnceLock::new();

/// The element of an added thread (its number among the added ones, its
/// index byte) in an array addressed by `by`.
fn element(by: By, k: usize, index: u8) -> usize {
    match by {
        By::Slot => index as usize + 1,
        By::Worker => index as usize,
        By::Thread | By::Rank => BUILT + k,
    }
}

/// The elements the build has in an array, and the elements it gets.
fn elements(by: By, highest: u8) -> (usize, usize) {
    match by {
        By::Slot => (BUILT + 1, highest as usize + 2),
        By::Worker => (BUILT, highest as usize + 1),
        By::Thread | By::Rank => (BUILT, 16),
    }
}

/// The bytes a moved array gets: every row where it is, and the last one
/// as long as the highest element needs.
fn room(t: &Table, highest: u8) -> usize {
    let (built, all) = elements(t.by, highest);
    t.len - built * t.stride + all * t.stride
}

impl Live {
    /// Calls `each` with the address of every added thread's element in
    /// every row of array `i`, and of the build's last element in that row.
    fn added_elements(&self, i: usize, mut each: impl FnMut(usize, usize)) {
        let t = &self.table.tables[i];
        let (built, _) = elements(t.by, 0);
        for &row in t.rows {
            let first = self.homes[i] + row;
            for (k, &index) in self.added.iter().enumerate() {
                each(first + element(t.by, k, index) * t.stride, first + (built - 1) * t.stride);
            }
        }
    }
}

#[inline(always)]
fn fx_hash_usize(v: usize) -> usize {
    (v as u64).wrapping_mul(0x517c_c1b7_2722_0a95).rotate_right(29) as usize
}

#[derive(Default)]
struct FxHasher(u64);

impl std::hash::Hasher for FxHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    #[inline(always)]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ (i as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type FxMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<FxHasher>>;
const TRACK_CELL_LEN: usize = 18;
type TrackCells = [std::sync::atomic::AtomicU64; TRACK_CELL_LEN];

#[repr(align(64))]
struct TrackShard {
    count: AtomicUsize,
    map: std::sync::RwLock<Option<FxMap<usize, &'static TrackCells>>>,
}

impl TrackShard {
    const fn new() -> Self {
        Self {
            count: AtomicUsize::new(0),
            map: std::sync::RwLock::new(None),
        }
    }
}

/// The pointers a texture's state record would hold for the queue slots
/// behind the build's five (two for each: `first_use_rec`, `worker_xrec`),
/// sharded across 64 cache-line-aligned buckets + per-thread 4-way TLS hot
/// cache to eliminate global `RwLock` + SipHash contention across 8 workers.
/// A record's cells are never taken away: the title clears a record it
/// allocates, and so are they then.
static TRACK_SHARDS: [TrackShard; 64] = [const { TrackShard::new() }; 64];

thread_local! {
    static TLS_TRACK: std::cell::Cell<[(usize, usize); 4]> = const { std::cell::Cell::new([(0, 0); 4]) };
}

/// Where record `entry` keeps pointer `kind` (0, 1) of queue slot `slot`
/// (5 to 13).
extern "C" fn track_cell(entry: usize, slot: usize, kind: usize) -> *const std::sync::atomic::AtomicU64 {
    let at = ((slot - BUILT) * 2 + kind).min(TRACK_CELL_LEN - 1);
    let tls_idx = (entry >> 5) & 3;
    let cached_ptr = TLS_TRACK.with(|tls| {
        let arr = tls.get();
        let (k, ptr) = arr[tls_idx];
        if k == entry && ptr != 0 { ptr } else { 0 }
    });
    if cached_ptr != 0 {
        // SAFETY: `cached_ptr` came from `Box::leak` of `TrackCells`, which lives forever.
        return unsafe { &(*(cached_ptr as *const TrackCells))[at] };
    }

    let shard = &TRACK_SHARDS[fx_hash_usize(entry) & 63];
    if shard.count.load(Ordering::Acquire) != 0
        && let Some(&cells) = shard.map.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|map| map.get(&entry))
    {
        let ptr = std::ptr::from_ref(cells) as usize;
        TLS_TRACK.with(|tls| {
            let mut arr = tls.get();
            arr[tls_idx] = (entry, ptr);
            tls.set(arr);
        });
        return &cells[at];
    }

    let mut guard = shard.map.write().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(FxMap::default);
    let cells = *map.entry(entry).or_insert_with(|| {
        let leaked = Box::leak(Box::new([const { std::sync::atomic::AtomicU64::new(0) }; TRACK_CELL_LEN]));
        shard.count.fetch_add(1, Ordering::Release);
        leaked
    });
    drop(guard);
    let ptr = std::ptr::from_ref(cells) as usize;
    TLS_TRACK.with(|tls| {
        let mut arr = tls.get();
        arr[tls_idx] = (entry, ptr);
        tls.set(arr);
    });
    &cells[at]
}

/// After the title cleared a record it just allocated (`entry`).
fn track_made(entry: usize, _: usize) {
    let shard = &TRACK_SHARDS[fx_hash_usize(entry) & 63];
    if shard.count.load(Ordering::Acquire) == 0 {
        return;
    }
    if let Some(cells) = shard.map.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|map| map.get(&entry)) {
        for cell in cells.iter() {
            cell.store(0, Ordering::Relaxed);
        }
    }
}

/// A view as the title keeps it (`rage_tex_view`): the texture at +8, the
/// range of its last transition at +0x12, its descriptor at +0x18.
#[repr(C, align(16))]
struct View([u8; 32]);

// Each added recording thread has its own unique `scaled >> 4` index byte
// (`[21, 22, 23]`), so per-thread TLS storage requires zero cross-thread locks.
thread_local! {
    static TLS_SHADOW_LAST: std::cell::Cell<((usize, usize, usize), usize)> = const { std::cell::Cell::new(((0, 0, 0), 0)) };
    static TLS_SHADOW_VIEWS: std::cell::RefCell<FxMap<(usize, usize, usize), usize>> = std::cell::RefCell::new(FxMap::default());
}

/// The view of target `index` of the row at `row` for the thread whose
/// index byte is `scaled / 16`. The title's five views of a target differ
/// in nothing but the range each thread writes before it uses its own
/// (they have one descriptor), and a use begins and ends within one call
/// on one thread: an added thread's is a copy of the first thread's, taken
/// again at every use so that it follows the title's making the views anew.
extern "C" fn shadow_view(row: usize, scaled: usize, index: usize) -> usize {
    let key = (row, scaled >> 4, index);
    let view = TLS_SHADOW_LAST.with(|last| {
        let (k, ptr) = last.get();
        if k == key && ptr != 0 {
            ptr
        } else {
            let ptr = TLS_SHADOW_VIEWS.with(|views| {
                *views
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| Box::leak(Box::new(View([0; 32]))) as *mut View as usize)
            });
            last.set((key, ptr));
            ptr
        }
    });
    unsafe {
        let first = *((*(row as *const usize) + index * 8) as *const usize);
        std::ptr::copy_nonoverlapping(first as *const u8, view as *mut u8, 32);
    }
    view
}

unsafe extern "C" {
    fn kn_shadow_view_r12();
    fn kn_shadow_view_r15();
    fn kn_track_load_first();
    fn kn_track_store_first();
    fn kn_track_clear_second();
    fn kn_track_load_second();
    fn kn_track_store_second();
    fn kn_track_clear_first();
}

// One routine for each of the six instructions (`track_slots`), called in
// its place: the instruction itself for a slot below five, else the same
// on the cell `track_cell` gives. `kn_track_cell` takes the record,
// the slot and the kind on the stack, returns the cell in rax and keeps
// every other register and the flags; the two that clear keep the flags
// themselves, the others stand before a `test` or a `cmp`.
std::arch::global_asm!(
    "
    .globl kn_track_cell
kn_track_cell:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {cell}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl kn_shadow_view
kn_shadow_view:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {view}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl kn_shadow_view_r12
kn_shadow_view_r12:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r12, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call kn_shadow_view
    lea rsp, [rsp + 24]
    mov r12, rax
    popfq
    ret

    .globl kn_shadow_view_r15
kn_shadow_view_r15:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r15, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call kn_shadow_view
    lea rsp, [rsp + 24]
    mov r15, rax
    popfq
    ret

    .globl kn_track_load_first
kn_track_load_first:
    cmp edi, 5
    jae 1f
    mov r12, [r13 + rdi*8]
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call kn_track_cell
    lea rsp, [rsp + 24]
    mov r12, [rax]
    pop rax
    ret

    .globl kn_track_store_first
kn_track_store_first:
    cmp edi, 5
    jae 1f
    mov [r13 + rdi*8], r12
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call kn_track_cell
    lea rsp, [rsp + 24]
    mov [rax], r12
    pop rax
    ret

    .globl kn_track_clear_second
kn_track_clear_second:
    pushfq
    cmp edi, 5
    jae 1f
    mov qword ptr [r13 + rdi*8 + 0x28], 0
    popfq
    ret
1:  push rax
    push r13
    push rdi
    push 1
    call kn_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret

    .globl kn_track_load_second
kn_track_load_second:
    cmp r12d, 5
    jae 1f
    mov rbx, [r14 + r12*8 + 0x28]
    ret
1:  push rax
    push r14
    push r12
    push 1
    call kn_track_cell
    lea rsp, [rsp + 24]
    mov rbx, [rax]
    pop rax
    ret

    .globl kn_track_store_second
kn_track_store_second:
    cmp r12d, 5
    jae 1f
    mov [r14 + r12*8 + 0x28], rbx
    ret
1:  push rax
    push r14
    push r12
    push 1
    call kn_track_cell
    lea rsp, [rsp + 24]
    mov [rax], rbx
    pop rax
    ret

    .globl kn_track_clear_first
kn_track_clear_first:
    pushfq
    cmp r12d, 5
    jae 1f
    mov qword ptr [r14 + r12*8], 0
    popfq
    ret
1:  push rax
    push r14
    push r12
    push 0
    call kn_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret
    ",
    cell = sym track_cell,
    view = sym shadow_view,
);

/// `frame_run_render_phases` as it was.
static RUN_PHASES: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_run_render_phases(list)`, whose first call makes the
/// recording threads: before that call, the added threads' elements of the
/// arrays marked so become copies of the build's last one (which no thread
/// has had for its own yet), their wait semaphores are made, and the
/// setters start to run for them too.
extern "system" fn run_phases(list: usize, b: usize, c: usize, d: usize) -> u64 {
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        let Some(live) = LIVE.get() else { return };
        let s = live.table;
        for (i, t) in s.tables.iter().enumerate() {
            if t.fill == Fill::Copy {
                // SAFETY: elements of an array of ours, `stride` long each;
                // no thread has an added element's index yet.
                live.added_elements(i, |element, last| unsafe {
                    std::ptr::copy_nonoverlapping(last as *const u8, element as *mut u8, t.stride);
                    for &at in t.fix {
                        let pointer = (element + at) as *mut usize;
                        if let Some(inside) = pointer.read().checked_sub(last).filter(|&inside| inside < t.stride) {
                            pointer.write(element + inside);
                        }
                    }
                });
            }
        }
        // SAFETY: the title's own maker of these semaphores, on its render
        // thread; the table of handles is ours, 16 long.
        let create: extern "system" fn(u32) -> usize = unsafe { std::mem::transmute(live.base + s.semaphore_create) };
        live.added_elements(s.wait_semaphores, |element, _| unsafe { (element as *mut usize).write(create(0)) });
        kn_loader::replay_for(live.added);
    });
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RUN_PHASES.load(Ordering::Acquire)) };
    original(list, b, c, d)
}

/// The function of `reset` as it was.
static RESET: AtomicUsize = AtomicUsize::new(0);

/// In place of the function that sets every element of an array to -1: the
/// function, then the same for the added threads' elements.
extern "system" fn reset(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RESET.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    if let Some(live) = LIVE.get() {
        let i = live.table.reset.1;
        let stride = live.table.tables[i].stride;
        // SAFETY: elements of an array of ours.
        live.added_elements(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, stride) });
    }
    result
}

/// After call `k` of `built`, whose rcx was `first`: the same for each
/// added thread's element, which lies as far behind the build's last as
/// its index says.
fn built(first: usize, k: usize) {
    let Some(live) = LIVE.get() else { return };
    let built = &live.table.built[k];
    let (count, _) = elements(built.by, 0);
    let rel = i32::from_le_bytes([built.call.bytes[1], built.call.bytes[2], built.call.bytes[3], built.call.bytes[4]]);
    let callee = (live.base + built.call.rva + 5).wrapping_add_signed(rel as isize);
    for &row in built.rows {
        let last = first.wrapping_add_signed(row);
        for (k, &index) in live.added.iter().enumerate() {
            let added = match built.into {
                Some(table) => live.homes[table] + element(built.by, k, index) * built.stride,
                None => last + (element(built.by, k, index) - (count - 1)) * built.stride,
            };
            // SAFETY: an element of an array of ours, or of an object the
            // title allocated as long as `grown` says; the function is the
            // one the title's call names, which takes the element only.
            unsafe {
                match built.act {
                    Act::Call => {
                        let call: extern "system" fn(usize) -> usize = std::mem::transmute(callee);
                        call(added);
                    }
                    Act::Copy => std::ptr::copy_nonoverlapping(last as *const u8, added as *mut u8, built.stride),
                }
            }
        }
    }
}

/// The functions that make and that refresh the slots' viewports, as they
/// were.
static VIEWPORTS_CREATE: AtomicUsize = AtomicUsize::new(0);
static VIEWPORTS_REFRESH: AtomicUsize = AtomicUsize::new(0);

/// The added threads' viewports of the table of seven: allocated if the
/// build's last is and they are not, and its bytes.
fn slot_viewports() {
    let Some(live) = LIVE.get() else { return };
    let v = &live.table.slot_viewports;
    let table = live.homes[v.table] as *mut usize;
    // SAFETY: the table of ours, as long as the highest index needs; the
    // title's allocator, on a thread of the title's.
    unsafe {
        let last = table.add(BUILT + 1).read();
        if last == 0 {
            return;
        }
        let allocate: extern "system" fn(usize) -> usize = std::mem::transmute(live.base + v.allocate);
        for &index in live.added {
            // A thread's slot, and the one after it.
            for entry in [index as usize + 1, index as usize + 2] {
                let mut viewport = table.add(entry).read();
                if viewport == 0 {
                    viewport = allocate(v.size);
                    if viewport == 0 {
                        continue;
                    }
                }
                std::ptr::copy_nonoverlapping(last as *const u8, viewport as *mut u8, v.size);
                table.add(entry).write(viewport);
            }
        }
    }
}

extern "system" fn viewports_create(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORTS_CREATE.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

extern "system" fn viewports_refresh(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORTS_REFRESH.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

/// The particle manager's three arrays at its end: (offset, bytes, fill).
fn particle_arrays(s: &Subrender) -> ([(usize, usize, u8); 3], usize) {
    let all = *s.added.iter().max().unwrap_or(&0) as usize + 1;
    let mut at = s.particles.size;
    let arrays = s.particles.arrays.map(|(_, stride, fill)| {
        let array = (at, all * stride, fill);
        at += (all * stride).next_multiple_of(8);
        array
    });
    (arrays, at.next_multiple_of(16))
}

/// The particle manager's constructor as it was.
static PARTICLES: AtomicUsize = AtomicUsize::new(0);

/// In place of the particle manager's constructor: the constructor, then
/// the arrays at the object's end filled as it fills the build's.
extern "system" fn particles(this: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(PARTICLES.load(Ordering::Acquire)) };
    let result = original(this, b, c, d);
    if let Some(live) = LIVE.get() {
        for (at, bytes, fill) in particle_arrays(live.table).0 {
            // SAFETY: the object is allocated as long as these arrays need.
            unsafe { std::ptr::write_bytes((this + at) as *mut u8, fill, bytes) };
        }
    }
    result
}

/// The async queue's length with an event for every slot.
fn async_queue_size(s: &Subrender) -> usize {
    (s.async_queue.events_at + (*s.added.iter().max().unwrap_or(&0) as usize + 2) * 8).next_multiple_of(16)
}

/// In place of the call of the async queue's constructor: the call, then
/// an event for every slot behind the build's six.
extern "system" fn async_queue(this: usize, b: usize, c: usize, d: usize) -> usize {
    let Some(live) = LIVE.get() else { return 0 };
    let q = &live.table.async_queue;
    let rel = i32::from_le_bytes([q.construct.bytes[1], q.construct.bytes[2], q.construct.bytes[3], q.construct.bytes[4]]);
    let target = (live.base + q.construct.rva + 5).wrapping_add_signed(rel as isize);
    // SAFETY: the constructor the title's call names, and its own maker of
    // these events; the object is allocated as long as the events need.
    unsafe {
        let constructor: extern "system" fn(usize, usize, usize, usize) -> usize = std::mem::transmute(target);
        let result = constructor(this, b, c, d);
        let create: extern "system" fn() -> usize = std::mem::transmute(live.base + q.event_create);
        for slot in BUILT + 1..(async_queue_size(live.table) - q.events_at) / 8 {
            ((this + q.events_at + slot * 8) as *mut usize).write(create());
        }
        result
    }
}

/// `mov byte [rax + flag], 1` as the title has it, then the index byte:
/// the thread's number (sil) for the build's five, or an added one's from
/// `added` (`[21..=25]` for threads 5..=9 and `[40..=43]` for threads 10..=13).
fn index_store_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.index_store.old.to_vec();
    if s.added.len() > 5 {
        let d1 = s.added[0] - BUILT as u8;
        let d2 = s.added[5] - (BUILT as u8 + 5) - d1;
        stub.extend([0x40, 0x80, 0xFE, BUILT as u8, 0x72, 0x0E]); // cmp sil, 5; jb +14
        stub.extend([0x40, 0x80, 0xFE, BUILT as u8 + 5, 0x72, 0x04]); // cmp sil, 10; jb +4
        stub.extend([0x40, 0x80, 0xC6, d2]); // add sil, d2 (14)
        stub.extend([0x40, 0x80, 0xC6, d1]); // add sil, d1 (16)
    } else {
        stub.extend([0x40, 0x80, 0xFE, BUILT as u8, 0x72, 0x04]); // cmp sil, 5; jb +4
        stub.extend([0x40, 0x80, 0xC6, s.added[0] - BUILT as u8]); // add sil, first - 5
    }
    stub.extend([0x40, 0x88, 0xB0]); // mov [rax + index], sil
    stub.extend((s.index_at as u32).to_le_bytes());
    stub.push(0xC3);
    stub
}

/// `movzx r10d, byte [rax + index]` as the title has it, then the
/// thread's number from an added thread's index byte (`[21..=25]` -> `5..=9`,
/// `[40..=43]` -> `10..=13`).
fn tag_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.tag_index.old.to_vec();
    if s.added.len() > 5 {
        let d1 = s.added[0] - BUILT as u8;
        let d2 = s.added[5] - (BUILT as u8 + 5) - d1;
        stub.extend([0x41, 0x80, 0xFA, s.added[0], 0x72, 0x0E]); // cmp r10b, 21; jb +14
        stub.extend([0x41, 0x80, 0xFA, s.added[5], 0x72, 0x04]); // cmp r10b, 40; jb +4
        stub.extend([0x41, 0x83, 0xEA, d2]); // sub r10d, 14
        stub.extend([0x41, 0x83, 0xEA, d1]); // sub r10d, 16
    } else {
        stub.extend([0x41, 0x80, 0xFA, s.added[0], 0x72, 0x04]); // cmp r10b, first; jb +4
        stub.extend([0x41, 0x83, 0xEA, s.added[0] - BUILT as u8]); // sub r10d, first - 5
    }
    stub.push(0xC3);
    stub
}

/// Widens the 38-byte inline `alloc_context_slot` CAS loop from `u8` to `u32`
/// without changing instruction lengths or relative branch displacements.
fn widened_slot_alloc(s: &Subrender) -> Vec<u8> {
    let mut new = s.context_slot_alloc.old.to_vec();
    debug_assert_eq!(new.len(), 38);
    new[0] = 0x8B; // mov ecx, dword ptr [mask]
    new[13] = 0xF7; // neg edx
    new[15] = 0x21; // and edx, ecx
    new[18] = 0x29; // sub r8d, edx
    new[23] = 0xB1; // lock cmpxchg dword ptr [mask], r8d
    new[29] = 0x39; // cmp ecx, eax
    new[35..38].copy_from_slice(&[0x89, 0xD0, 0x90]); // mov eax, edx; nop
    new
}

/// Widens the 7-byte `free_context_slot` atomic OR from `u8` to `u32`.
fn widened_slot_free(s: &Subrender) -> Vec<u8> {
    let mut new = s.context_slot_free.old.to_vec();
    debug_assert_eq!(new.len(), 7);
    new[1] = 0x09; // lock or dword ptr [mask], eax
    new
}

/// Stub replacing `mov byte [mask], 0x1F` with a 32-bit dword store of
/// `(1u32 << threads) - 1` while preserving all registers and `RFLAGS`.
fn context_slots_dword_stub(base: usize, s: &Subrender, threads: usize) -> Vec<u8> {
    let old = s.context_slots.old;
    let disp = i32::from_le_bytes([old[2], old[3], old[4], old[5]]);
    let mask_addr = (base + s.context_slots.rva + old.len()).wrapping_add_signed(disp as isize);
    let mask_val = ((1u64 << threads) - 1) as u32;
    let mut stub = Vec::with_capacity(19);
    stub.push(0x50); // push rax
    stub.extend([0x48, 0xB8]); // movabs rax, mask_addr
    stub.extend((mask_addr as u64).to_le_bytes());
    stub.extend([0xC7, 0x00]); // mov dword ptr [rax], mask_val
    stub.extend(mask_val.to_le_bytes());
    stub.push(0x58); // pop rax
    stub.push(0xC3); // ret
    stub
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn GetProcessAffinityMask(
        process: *mut std::ffi::c_void,
        process_affinity_mask: *mut usize,
        system_affinity_mask: *mut usize,
    ) -> i32;
    fn GetLogicalProcessorInformationEx(
        relationship_type: u32,
        buffer: *mut u8,
        returned_length: *mut u32,
    ) -> i32;
}

/// Computes how many logical processors inside `process_mask` are available to
/// Title + `subrender` threads under `cores_mode` (`fast` by default, `ccd0`,
/// `title`, or `free`), given group-0 `cores` `(efficiency_class, mask)` and L3
/// `caches` `(size_bytes, mask)`.
fn title_logical_cpus_for_topology(
    cores_mode: Option<&str>,
    cores: &[(u8, u64)],
    caches: &[(u64, u64)],
    process_mask: u64,
) -> usize {
    if process_mask == 0 {
        return 16;
    }
    let total_process_lps = process_mask.count_ones() as usize;
    if total_process_lps <= 12 {
        return total_process_lps;
    }
    let mode_lower = cores_mode.map(|s| s.trim().to_ascii_lowercase());
    if matches!(mode_lower.as_deref(), Some("free" | "title")) {
        return total_process_lps;
    }
    let ccd0_requested = matches!(mode_lower.as_deref(), Some("ccd0"));
    let Some(fastest) = cores.iter().map(|&(class, _)| class).max() else {
        return total_process_lps;
    };
    let mut fast_cores: Vec<u64> = cores
        .iter()
        .filter(|&&(class, mask)| class == fastest && mask != 0)
        .map(|&(_, mask)| mask)
        .collect();
    if fast_cores.is_empty() {
        return total_process_lps;
    }
    fast_cores.sort_unstable_by_key(|mask| mask.trailing_zeros());
    let fast = fast_cores.iter().fold(0u64, |all, &mask| all | mask);

    let mut l3: Vec<(u64, u64)> = caches
        .iter()
        .copied()
        .filter(|&(_, mask)| mask & fast != 0)
        .collect();
    l3.sort_unstable_by_key(|&(_, mask)| (mask & fast).trailing_zeros());

    if ccd0_requested && l3.len() >= 2 {
        let wanted = l3[0].1 & fast & process_mask;
        if wanted != 0 {
            return wanted.count_ones() as usize;
        }
    }

    let largest = l3.iter().map(|&(size, _)| size).max();
    let under = l3
        .iter()
        .filter(|&&(size, _)| Some(size) == largest)
        .fold(0u64, |all, &(_, mask)| all | mask);
    let better = if under & fast != 0 { under & fast } else { fast };
    let wanted = better & process_mask;
    if wanted != 0 && wanted != process_mask {
        return wanted.count_ones() as usize;
    }

    let allowed_cores: Vec<u64> = fast_cores
        .into_iter()
        .map(|mask| mask & process_mask)
        .filter(|&mask| mask != 0)
        .collect();

    // Symmetric Dual-CCD desktop CPUs (`12`–`16` physical cores across `>= 2`
    // `>= 16 MiB` L3 CCDs, e.g. Ryzen 9 9900X `6+6` or 9950X `8+8`):
    // `placement` confines Title + `subrender` to `CCD0`.
    if l3.len() >= 2 && l3[0].0 >= (16 << 20) && allowed_cores.len() <= 16 {
        let ccd0_mask = l3[0].1 & fast & process_mask;
        let other_mask = process_mask & !ccd0_mask;
        let ccd0_cores = allowed_cores
            .iter()
            .filter(|&&c| c & ccd0_mask != 0)
            .count();
        if ccd0_mask != 0 && other_mask != 0 && ccd0_cores >= 6 {
            return ccd0_mask.count_ones() as usize;
        }
    }

    if allowed_cores.len() >= 16 {
        let title_mask = allowed_cores[..14]
            .iter()
            .fold(0u64, |all, &mask| all | mask);
        if title_mask != 0 {
            return title_mask.count_ones() as usize;
        }
    }

    total_process_lps
}

#[cfg(windows)]
fn query_processor_entries(relation: u32) -> Option<Vec<Vec<u8>>> {
    let mut len = 0u32;
    // SAFETY: first call with null buffer queries the required byte size.
    unsafe {
        GetLogicalProcessorInformationEx(relation, std::ptr::null_mut(), &mut len);
    }
    if len == 0 {
        return None;
    }
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `words` is 8-byte aligned and holds at least `len` bytes.
    let ok = unsafe {
        GetLogicalProcessorInformationEx(relation, words.as_mut_ptr().cast(), &mut len)
    };
    if ok == 0 {
        return None;
    }
    let bytes: Vec<u8> = words
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .take(len as usize)
        .collect();
    let word = |b: &[u8], at: usize, n: usize| -> u64 {
        b[at..at + n]
            .iter()
            .rev()
            .fold(0u64, |v, &x| (v << 8) | u64::from(x))
    };
    let mut entries = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let size = word(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if word(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

#[cfg(windows)]
fn active_title_logical_cpus() -> usize {
    let mut process_mask = 0usize;
    let mut system_mask = 0usize;
    // SAFETY: queries the current process pseudo-handle's affinity mask.
    let ok = unsafe {
        GetProcessAffinityMask(GetCurrentProcess(), &mut process_mask, &mut system_mask)
    };
    if ok == 0 || process_mask == 0 {
        return std::thread::available_parallelism().map_or(16, |n| n.get());
    }
    let mask_u64 = process_mask as u64;
    if mask_u64.count_ones() <= 12 {
        return mask_u64.count_ones() as usize;
    }
    let word = |b: &[u8], at: usize, n: usize| -> u64 {
        b[at..at + n]
            .iter()
            .rev()
            .fold(0u64, |v, &x| (v << 8) | u64::from(x))
    };
    let mut cores = Vec::new();
    if let Some(entries) = query_processor_entries(0) {
        for entry in entries {
            if entry.len() < 48 || word(&entry, 30, 2) != 1 || word(&entry, 40, 2) != 0 {
                return mask_u64.count_ones() as usize;
            }
            cores.push((entry[9], word(&entry, 32, 8)));
        }
    }
    let caches: Vec<(u64, u64)> = query_processor_entries(2)
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry.len() >= 56 && entry[8] == 3 && word(entry, 48, 2) == 0)
        .map(|entry| (word(&entry, 12, 4), word(&entry, 40, 8)))
        .collect();
    let cores_mode = kn_core::env_var("KN_CORES").ok();
    title_logical_cpus_for_topology(cores_mode.as_deref(), &cores, &caches, mask_u64)
}

#[cfg(not(windows))]
fn active_title_logical_cpus() -> usize {
    std::thread::available_parallelism().map_or(16, |n| n.get())
}

/// Picks the default parallel recording thread count from the logical
/// processors available to Title + `subrender` (capped by `most`, up to the
/// hard 8-thread structural ceiling of the title's 12-slot
/// `[res + 0x88 + ctx_id * 8]` resource header mask `0x75e7eb8 = 0x0fff` and
/// 8-slot `context_slots` array):
/// - `active_logical_cpus < 8`: `5.min(most)` (leaves the title at its built-in
///   5 recording threads on `<= 6`-thread CPUs).
/// - `active_logical_cpus < 12` (`8..=11`, e.g. 4C/8T SMT or 8-core non-SMT):
///   `6.min(most)`.
/// - `active_logical_cpus >= 12` (e.g. 6 physical cores / 12 threads on Ryzen 9
///   9900X `CCD0` or a 6C/12T Ryzen 5, 8-core `CCD0` 16 threads on 9950X /
///   9800X3D, or 14-core workstation 28 threads): `8.min(most)` (`most` when
///   `most == 8`), hiding single-channel DDR5 L3 miss stalls during D3D12
///   command-list recording via 2-way SMT.
fn default_recording_threads(most: usize, active_logical_cpus: usize) -> usize {
    if active_logical_cpus < 8 {
        BUILT.min(most)
    } else if active_logical_cpus < 12 {
        6.min(most)
    } else {
        8.min(most)
    }
}

/// The recording threads to run, if more than the build's: what
/// `KN_SUBRENDER_WORKERS` asks for (`5..=8`), else [`default_recording_threads`]
/// (`5` on `< 8` active logical CPUs, `6` on `8..12`, `8` on `>= 12`).
fn asked(most: usize) -> Option<usize> {
    let Ok(text) = kn_core::env_var("SUBRENDER_WORKERS") else {
        let active_logical = active_title_logical_cpus();
        let picked = default_recording_threads(most, active_logical);
        return (picked > BUILT).then_some(picked);
    };
    match text.trim().parse::<usize>() {
        Ok(n) if n == BUILT => None,
        Ok(n) if (BUILT + 1..=most).contains(&n) => Some(n),
        _ => {
            tracing::warn!("recording threads: KN_SUBRENDER_WORKERS={text} is not {BUILT} to {most}; the title keeps its {BUILT}");
            None
        }
    }
}

/// Gives the title in the image at `base` the recording threads
/// [`asked`] says, if it is a build we have the table
/// for. Call before any other hook is placed (a detour's moved
/// instructions would keep an address this aims elsewhere) and before the
/// title runs.
pub fn recording_threads(blake3_hex: &str, base: usize) {
    let Some(s) = kn_game::hooks::hooks(blake3_hex).and_then(|h| h.subrender) else {
        tracing::warn!("hook: none for this build (recording threads); the title keeps its {BUILT}");
        return;
    };
    // Hard cap at 8 recording threads: main/compute contexts + 8 subrender
    // contexts consume the title's 12 inline resource-header slots (`0x0fff` at
    // `0x75e7eb8`, `[res + 0x88 + ctx_id * 8]`) and 8 `context_slots` entries.
    let max_threads = (BUILT + s.added.len().min(kn_loader::MAX_ADDED)).min(8);
    let Some(threads) = asked(max_threads) else { return };
    let added = &s.added[..threads - BUILT];
    let Some(tls) = kn_loader::title_tls_index() else {
        tracing::warn!("recording threads: the title's TLS index is not known; the title keeps its {BUILT}");
        return;
    };
    let highest = *s.added.iter().max().unwrap_or(&0);

    // 1. The arrays.
    let moved: Vec<kn_loader::Moved> = s
        .tables
        .iter()
        .map(|t| kn_loader::Moved { rva: t.rva as u32, len: t.len as u32, room: room(t, highest) as u32, sites: t.sites, extra: t.extra, fields: t.fields })
        .collect();
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`; no title code has run and no hook is placed.
    let homes = match unsafe { kn_loader::move_data(base, &moved) } {
        Ok(homes) => homes,
        Err(e) => {
            tracing::warn!("recording threads: the title's arrays not moved: {e}; the title keeps its {BUILT}");
            return;
        }
    };
    let sites: u32 = s.tables.iter().map(|t| t.sites).sum();
    tracing::debug!("hook: recording threads: {} arrays moved, {sites} instructions aimed at them", s.tables.len());
    let live = LIVE.get_or_init(|| Live { table: s, base, homes, added });
    for (i, t) in s.tables.iter().enumerate() {
        if t.fill == Fill::Ones {
            // SAFETY: elements of an array of ours.
            live.added_elements(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, t.stride) });
        }
    }

    match place(s, base, tls, threads) {
        Ok(replayed) => tracing::info!(
            "recording threads: {threads} (index bytes {added:?} for the added ones), {replayed} setters reach each; async compute off"
        ),
        Err(e) => tracing::warn!("recording threads: {e}; the title keeps its {BUILT}"),
    }
}

/// Steps 3 to 5, the count last: with any of them missing the title keeps
/// its five threads.
fn place(s: &'static Subrender, base: usize, tls: u32, threads: usize) -> Result<usize, String> {
    // SAFETY (every call below): the table is for this exact image (its
    // hash), mapped at `base`; each patch compares the bytes it replaces,
    // each detour decodes the function it is placed in, and no title code
    // runs yet.
    let patch = |what: &str, rva: usize, old: &[u8], new: &[u8]| unsafe {
        kn_loader::patch(base + rva, old, new).map_err(|e| format!("{what} at title+{rva:#x} not patched: {e}"))
    };
    let ends = |starts: &[usize]| -> Result<Vec<(usize, usize)>, String> {
        let rvas: Vec<u32> = starts.iter().map(|&f| f as u32).collect();
        unsafe { kn_loader::function_ends(base, &rvas) }
            .iter()
            .zip(starts)
            .map(|(end, &start)| end.map(|end| (base + start, base + end as usize)).ok_or(format!("title+{start:#x} is no function of the image")))
            .collect()
    };
    let detour = |what: &str, rva: usize, hook: usize, original: &AtomicUsize| -> Result<(), String> {
        let (start, end) = ends(&[rva])?[0];
        unsafe { kn_loader::detour_found(start, end, hook, original) }.map_err(|e| format!("{what} at title+{rva:#x} not placed: {e}"))
    };
    let with_last = |site: &kn_game::subrender::Site, last: &[u8]| -> Vec<u8> {
        let mut new = site.old.to_vec();
        let at = new.len() - last.len();
        new[at..].copy_from_slice(last);
        new
    };

    // 3. The setters.
    kn_loader::replay_bytes(tls, s.flag_at, s.index_at);
    let dirty = LIVE.get().map_or(0, |live| live.homes[s.dirty_words]);
    kn_loader::replay_dirty(std::array::from_fn(|row| dirty + s.tables[s.dirty_words].rows[row]));
    let starts: Vec<usize> = s.replay.iter().map(|&(start, _)| start).collect();
    let functions: Vec<(usize, usize, u32)> = ends(&starts)?.iter().zip(s.replay).map(|(&(start, end), &(_, dirty))| (start, end, dirty)).collect();
    let failed = unsafe { kn_loader::replay_install(&functions) };
    if let Some((at, e)) = failed.first() {
        return Err(format!("{} of {} setters not detoured, the first at {at:#x}: {e}", failed.len(), s.replay.len()));
    }

    // 5. Arrays inside objects, and elements the title constructs.
    let p = &s.particles;
    let (arrays, size) = particle_arrays(s);
    patch("the particle manager's size", p.alloc.rva, p.alloc.old, &with_last(&p.alloc, &(size as u32).to_le_bytes()))?;
    patch("the particle manager's size", p.free.rva, p.free.old, &with_last(&p.free, &(size as u32).to_le_bytes()))?;
    detour("the particle manager's constructor", p.constructor, particles as *const () as usize, &PARTICLES)?;
    for &(rva, array) in p.uses {
        patch("a particle array's offset", rva, &(p.arrays[array].0 as u32).to_le_bytes(), &(arrays[array].0 as u32).to_le_bytes())?;
    }
    let q = &s.async_queue;
    let size = (async_queue_size(s) as u32).to_le_bytes();
    patch("the async queue's size", q.alloc.rva, q.alloc.old, &with_last(&q.alloc, &size))?;
    patch("the async queue's size", q.free.rva, q.free.old, &with_last(&q.free, &size))?;
    unsafe { kn_loader::call_site(base + q.construct.rva, &q.construct.bytes, async_queue as *const () as usize) }
        .map_err(|e| format!("the async queue's constructor call not replaced: {e}"))?;
    for (k, b) in s.built.iter().enumerate() {
        unsafe { kn_loader::call_after(base + b.call.rva, &b.call.bytes, built, k) }
            .map_err(|e| format!("the call at title+{:#x} not replaced: {e}", b.call.rva))?;
    }
    let highest = *s.added.iter().max().unwrap_or(&0);
    let extra_viewport_bytes = u32::from(highest.saturating_sub(25)) * 0x730;
    for (site, size) in s.grown {
        let grown_size = size + extra_viewport_bytes;
        patch("an object's size", site.rva, site.old, &with_last(site, &grown_size.to_le_bytes()))?;
    }
    detour("the slot viewports' maker", s.slot_viewports.create, viewports_create as *const () as usize, &VIEWPORTS_CREATE)?;
    detour("the slot viewports' refresh", s.slot_viewports.refresh, viewports_refresh as *const () as usize, &VIEWPORTS_REFRESH)?;
    detour("the reset of an array", s.reset.0, reset as *const () as usize, &RESET)?;

    // 4. Counted or encoded by thread.
    unsafe { kn_loader::call_stub(base + s.tag_index.rva, s.tag_index.old, &tag_stub(s)) }
        .map_err(|e| format!("the waiter's tag at title+{:#x} not patched: {e}", s.tag_index.rva))?;
    unsafe { kn_loader::call_stub(base + s.index_store.rva, s.index_store.old, &index_store_stub(s)) }
        .map_err(|e| format!("the index byte's store at title+{:#x} not patched: {e}", s.index_store.rva))?;
    // Every rank the table of ours has an entry for; the title fills as
    // many as it has threads and the rest stay 0, which is what a rank
    // without an entry gets.
    for bound in &s.rank_bounds {
        patch("a rank bound", bound.rva, bound.old, &with_last(bound, &[(BUILT + s.added.len() - 1) as u8]))?;
    }
    let routines: [unsafe extern "C" fn(); 6] = [
        kn_track_load_first,
        kn_track_store_first,
        kn_track_clear_second,
        kn_track_load_second,
        kn_track_store_second,
        kn_track_clear_first,
    ];
    for (site, routine) in s.track_slots.iter().zip(routines) {
        // `jmp [rip]` and the routine's address: the title's call of the
        // stub goes on into the routine, which returns to the title.
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { kn_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a state record's slot at title+{:#x} not patched: {e}", site.rva))?;
    }
    let views: [unsafe extern "C" fn(); 2] = [kn_shadow_view_r12, kn_shadow_view_r15];
    for (site, routine) in s.shadow_views.iter().zip(views) {
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { kn_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a shadow map's view at title+{:#x} not patched: {e}", site.rva))?;
    }
    unsafe { kn_loader::call_after(base + s.track_made.rva, &s.track_made.bytes, track_made, 0) }
        .map_err(|e| format!("the state record's clearing at title+{:#x} not replaced: {e}", s.track_made.rva))?;
    if threads > 8 {
        patch("context slot alloc u32 widening", s.context_slot_alloc.rva, s.context_slot_alloc.old, &widened_slot_alloc(s))?;
        patch("context slot free u32 widening", s.context_slot_free.rva, s.context_slot_free.old, &widened_slot_free(s))?;
        unsafe {
            kn_loader::call_stub(
                base + s.context_slots.rva,
                s.context_slots.old,
                &context_slots_dword_stub(base, s, threads),
            )
        }
        .map_err(|e| format!("the contexts' 32-bit slot mask at title+{:#x} not patched: {e}", s.context_slots.rva))?;
    } else {
        patch("the contexts' slot mask", s.context_slots.rva, s.context_slots.old, &with_last(&s.context_slots, &[((1u32 << threads) - 1) as u8]))?;
    }
    detour("frame_run_render_phases", s.run_phases, run_phases as *const () as usize, &RUN_PHASES)?;
    patch("async compute's switch", s.async_compute.rva, s.async_compute.old, &with_last(&s.async_compute, &[0]))?;
    patch("the count", s.count.rva, s.count.old, &with_last(&s.count, &(threads as u32).to_le_bytes()))?;
    Ok(s.replay.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RETAIL_HASH: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

    #[test]
    fn default_recording_threads_adapts_for_6_core_ccd0_and_respects_8_thread_cap() {
        // < 8 active logical CPUs -> 5 (keeps the title's built-in 5 recording threads)
        assert_eq!(default_recording_threads(8, 4), 5);
        assert_eq!(default_recording_threads(8, 6), 5);
        assert_eq!(default_recording_threads(8, 7), 5);

        // 8..12 active logical CPUs -> 6
        assert_eq!(default_recording_threads(8, 8), 6);
        assert_eq!(default_recording_threads(8, 10), 6);
        assert_eq!(default_recording_threads(8, 11), 6);

        // >= 12 active logical CPUs (e.g. 6C/12T CCD0 on Ryzen 9 9900X, 8-core CCD0 16T on 9950X / 9800X3D, or 14C/28T workstation) -> 8
        assert_eq!(default_recording_threads(8, 12), 8);
        assert_eq!(default_recording_threads(5, 12), 5);
        assert_eq!(default_recording_threads(8, 13), 8);
        assert_eq!(default_recording_threads(8, 16), 8);
        assert_eq!(default_recording_threads(8, 24), 8);
        assert_eq!(default_recording_threads(8, 28), 8);
        assert_eq!(default_recording_threads(8, 36), 8);
        assert_eq!(default_recording_threads(10, 36), 8);
    }

    #[test]
    fn title_logical_cpus_detects_6_core_ccd0_and_process_affinity_masks() {
        let smt = |count: usize| -> Vec<(u8, u64)> {
            (0..count).map(|i| (0u8, 0b11u64 << (i * 2))).collect()
        };

        // Externally pinned process affinity mask (`0-11` = 12 LPs) -> 12 -> 8 threads
        let r9_12c = smt(12);
        let r9_caches = vec![(32 << 20, 0x0000_0fff), (32 << 20, 0x00ff_f000)];
        assert_eq!(
            title_logical_cpus_for_topology(None, &r9_12c, &r9_caches, 0x0000_0fff),
            12
        );

        // Unpinned 9900X (`6+6` = 24 LPs in process mask, Dual-CCD split pins Title to CCD0 `0-11`) -> 12 -> 8 threads
        let active_9900x =
            title_logical_cpus_for_topology(None, &r9_12c, &r9_caches, 0x00ff_ffff);
        assert_eq!(active_9900x, 12);
        assert_eq!(default_recording_threads(8, active_9900x), 8);

        // `KN_CORES=free` on 9900X uses full 24-LP process mask -> 24 -> 8 threads
        let free_9900x =
            title_logical_cpus_for_topology(Some("free"), &r9_12c, &r9_caches, 0x00ff_ffff);
        assert_eq!(free_9900x, 24);
        assert_eq!(default_recording_threads(8, free_9900x), 8);

        // Unpinned 9950X (`8+8` = 32 LPs, CCD0 `0-15` = 16 LPs) -> 16 -> 8 threads
        let r9_16c = smt(16);
        let r9_16c_caches = vec![(32 << 20, 0x0000_ffff), (32 << 20, 0xffff_0000)];
        let active_9950x =
            title_logical_cpus_for_topology(None, &r9_16c, &r9_16c_caches, 0xffff_ffff);
        assert_eq!(active_9950x, 16);
        assert_eq!(default_recording_threads(8, active_9950x), 8);
    }

    #[test]
    fn index_and_tag_mapping_round_trips_all_added_threads() {
        let s = kn_game::hooks::hooks(RETAIL_HASH)
            .and_then(|h| h.subrender)
            .expect("retail subrender table");
        assert_eq!(s.added, &[21, 22, 23, 24, 25]);
        let d1 = s.added[0] - BUILT as u8;
        for tid in 0..8 {
            let mut idx = tid as u8;
            if idx >= BUILT as u8 {
                idx += d1;
            }
            let expected_idx = if tid < BUILT { tid as u8 } else { s.added[tid - BUILT] };
            assert_eq!(idx, expected_idx, "thread {tid} index mismatch");

            let mut tag = u32::from(idx);
            if idx >= s.added[0] {
                tag -= u32::from(d1);
            }
            assert_eq!(tag as usize, tid, "thread {tid} tag mismatch");
        }
    }
}
