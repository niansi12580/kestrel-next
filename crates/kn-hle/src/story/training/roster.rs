//! ScriptCharacterPhysique in the offline 1.0.2.1 guest. Layout and
//! progression rules: Kerosene #134 / #160, see NOTICE.txt. This is not
//! a save-file editor. Only the host's registered story fiber enters here.
//! The UI receives levels and an opaque generation, never an address.
use super::{Lead, Progress};
use std::time::{Duration, Instant};

const MAX_BYTES: usize = 64 << 20;
const CHUNK: usize = 512 << 10;
const HEADER: usize = 40;
const ENTRY: usize = 24;
const OWNER: usize = 88;
const RECORD: usize = 56;
const FIELD: [usize; 9] = [4, 20, 24, 28, 32, 36, 40, 44, 48];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::story) struct Region {
    first: usize,
    size: usize,
    map_type: usize,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
fn wide(bytes: &[u8], at: usize) -> Option<usize> {
    Some(usize::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

impl Region {
    #[cfg(windows)]
    pub(in crate::story) fn current() -> Option<Self> {
        // The emulator's verified, already mapped guest image. Its script
        // heap can be rebuilt on a load, so do not keep a slice into it.
        let image = crate::runtime::main_image()?;
        let mut header = Vec::with_capacity(64);
        if crate::vehicle::copy_out(image.checked_add(0x0abc_e178)? as u64, 64, &mut header) != 64 {
            return None;
        }
        let r = Self {
            first: wide(&header, 0)?,
            size: wide(&header, 56)?,
            map_type: image.checked_add(0x0abc_4750)?,
        };
        r.valid().then_some(r)
    }

    fn valid(self) -> bool {
        self.first >= 65536
            && self.first.is_multiple_of(8)
            && self.map_type >= 65536
            && (4096..=MAX_BYTES).contains(&self.size)
            && self
                .first
                .checked_add(self.size)
                .is_some_and(|end| end <= isize::MAX as usize)
    }

    // Only ordinary, writable guest data, never an image or an executable,
    // guarded or reserved page. Check every span again on a commit.
    fn resident(self, at: usize, len: usize) -> bool {
        if !self.valid()
            || at < self.first
            || len == 0
            || len > self.size
            || at - self.first > self.size - len
        {
            return false;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Memory::{
                MEM_COMMIT, MEM_MAPPED, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE,
                PAGE_WRITECOPY, VirtualQuery,
            };
            let mut cursor = at;
            while cursor < at + len {
                let mut view = MEMORY_BASIC_INFORMATION::default();
                // SAFETY: only queries the host's own guest allocation metadata.
                if unsafe { VirtualQuery(cursor as _, &mut view, size_of::<MEMORY_BASIC_INFORMATION>()) }
                    == 0
                    || view.State != MEM_COMMIT
                    || !matches!(view.Type, MEM_PRIVATE | MEM_MAPPED)
                    || !matches!(view.Protect, PAGE_READWRITE | PAGE_WRITECOPY)
                {
                    return false;
                }
                let Some(next) = (view.BaseAddress as usize).checked_add(view.RegionSize) else {
                    return false;
                };
                if next <= cursor {
                    return false;
                }
                cursor = next;
            }
            true
        }
        #[cfg(not(windows))]
        false
    }

    fn read(self, at: usize, n: usize, buf: &mut Vec<u8>) -> bool {
        buf.clear();
        self.resident(at, n) && crate::vehicle::copy_out(at as u64, n, buf) == n
    }

    fn capacity(self, at: usize, scratch: &mut Vec<u8>) -> Option<usize> {
        if !at.is_multiple_of(8)
            || !self.read(at, HEADER, scratch)
            || wide(scratch, 0)? != self.map_type
            || wide(scratch, 16)? != ENTRY
        {
            return None;
        }
        let cap = word(scratch, 12)? as usize;
        let count = word(scratch, 8)? as usize;
        (count > 0 && count <= cap && cap <= 256 && self.resident(at, HEADER + cap * ENTRY))
            .then_some(cap)
    }

    #[cfg(test)]
    pub(in crate::story) fn fixture(bytes: &mut [u64], map_type: usize) -> Self {
        Self {
            first: bytes.as_mut_ptr() as usize,
            size: std::mem::size_of_val(bytes),
            map_type,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Binding {
    map: usize,
    index: usize,
    owner: usize,
    record: usize,
}

impl Binding {
    // A level-shaped byte sequence alone is not evidence of a live record.
    // Require the map type, slot, owner, lead, index and scope to agree.
    fn resolve(
        region: Region,
        lead: Lead,
        map: usize,
        index: usize,
        buf: &mut Vec<u8>,
    ) -> Option<(Self, Progress)> {
        let cap = region.capacity(map, buf)?;
        if index >= cap
            || !region.read(map + HEADER + index * ENTRY, ENTRY, buf)
            || wide(buf, 8)? != lead.key() as usize
        {
            return None;
        }
        let owner = wide(buf, 16)?;
        if !owner.is_multiple_of(8)
            || !region.read(owner, OWNER, buf)
            || word(buf, 12)? != lead.key()
            || word(buf, 16)? != lead as u32
            || word(buf, 20)? != lead.scope()
        {
            return None;
        }
        let obj = wide(buf, 80)?;
        if !obj.is_multiple_of(8) || !region.resident(obj, RECORD + 8) {
            return None;
        }
        let separate = |a: usize, len: usize, b: usize, n: usize| a + len <= b || b + n <= a;
        if !separate(owner, OWNER, obj, RECORD + 8)
            || !separate(map, HEADER + cap * ENTRY, obj, RECORD + 8)
            || !separate(map, HEADER + cap * ENTRY, owner, OWNER)
        {
            return None;
        }
        let record = obj + 8;
        if !region.read(record, RECORD, buf) || word(buf, 0)? != lead.key() {
            return None;
        }
        let rank = |at| u8::try_from(word(buf, at)?).ok()?.checked_add(1);
        let progress = Progress {
            level: [rank(20)?, rank(32)?, rank(44)?],
            points: [
                word(buf, 24)? as i32,
                word(buf, 36)? as i32,
                word(buf, 48)? as i32,
            ],
            sessions: [word(buf, 28)? as i32, word(buf, 40)? as i32],
            body: word(buf, 4)? as i32,
            weight: word(buf, 8)? as i32,
        };
        progress.valid(lead).then_some((
            Self {
                map,
                index,
                owner,
                record,
            },
            progress,
        ))
    }

    fn read(self, region: Region, lead: Lead, buf: &mut Vec<u8>) -> Option<Progress> {
        let (live, p) = Self::resolve(region, lead, self.map, self.index, buf)?;
        (live == self).then_some(p)
    }
}

#[derive(Default)]
pub(super) struct Roster {
    owner: Option<(Region, Lead)>,
    bound: Option<Binding>,
    candidate: Option<Binding>,
    offset: usize,
    retry: Option<Instant>,
    retry_count: u32,
    page: Vec<u8>,
    buf: Vec<u8>,
    // Incremented on any lost link. UI confirmations and locks are scoped
    // to this generation even if the same ped id is later recycled.
    pub serial: u64,
}

impl Roster {
    pub fn forget(&mut self) {
        self.owner = None;
        self.bound = None;
        self.restart();
        self.retry_count = 0;
        self.serial = self.serial.wrapping_add(1);
    }

    fn restart(&mut self) {
        self.offset = 0;
        self.candidate = None;
        self.retry = None;
    }

    fn back_off(&mut self, now: Instant) {
        self.restart();
        self.retry = Some(now + Duration::from_secs((2u64 << self.retry_count.min(4)).min(30)));
        self.retry_count = self.retry_count.saturating_add(1);
    }

    pub fn read(&mut self, region: Region, lead: Lead, now: Instant, discover: bool) -> Option<Progress> {
        if !region.valid() {
            self.forget();
            return None;
        }
        if self.owner != Some((region, lead)) {
            self.forget();
            self.owner = Some((region, lead));
        }
        if let Some(b) = self.bound {
            if let Some(data) = b.read(region, lead, &mut self.buf) {
                return Some(data);
            }
            self.forget();
            return None;
        }
        if !discover || self.retry.is_some_and(|t| now < t) {
            return None;
        }
        // Pay for discovery only on the dedicated page, in bounded pieces.
        // Never cache a candidate until uniqueness is checked to the end.
        let n = (region.size - self.offset).min(CHUNK);
        let start = region.first + self.offset;
        if !region.read(start, n, &mut self.page) {
            self.back_off(now);
            return None;
        }
        let mut examined = 0;
        let mut ambiguous = false;
        for (i, word) in self.page.chunks_exact(8).enumerate() {
            if word != region.map_type.to_le_bytes() {
                continue;
            }
            let map = start + i * 8;
            examined += 1;
            if examined > 128 {
                // A densely populated chunk may take several ticks. Resume
                // at the first unexamined header, never discard candidates.
                self.offset += i * 8;
                self.retry = Some(now + Duration::from_millis(15));
                return None;
            }
            let Some(cap) = region.capacity(map, &mut self.buf) else {
                continue;
            };
            if !region.read(map + HEADER, cap * ENTRY, &mut self.buf) {
                ambiguous = true;
                break;
            }
            let mut slots = Vec::new();
            for (slot, entry) in self.buf.chunks_exact(ENTRY).enumerate() {
                if wide(entry, 8) == Some(lead.key() as usize) {
                    slots.push(slot);
                }
            }
            for slot in slots {
                if let Some((binding, _)) = Binding::resolve(region, lead, map, slot, &mut self.buf) {
                    if self.candidate.is_some_and(|c| c.record != binding.record) {
                        ambiguous = true;
                        break;
                    }
                    self.candidate = Some(binding);
                }
            }
            if ambiguous {
                break;
            }
        }
        if ambiguous {
            if self.retry_count == 0 {
                tracing::warn!(?lead, "training: ambiguous roster; writes suspended");
            }
            self.back_off(now);
            return None;
        }
        self.offset += n;
        if self.offset < region.size {
            self.retry = Some(now + Duration::from_millis(15));
            return None;
        }
        let found = self.candidate.take();
        if let Some(b) = found
            && let Some(p) = b.read(region, lead, &mut self.buf)
        {
            self.restart();
            self.bound = Some(b);
            self.retry_count = 0;
            return Some(p);
        }
        if self.retry_count == 0 {
            tracing::info!(
                ?lead,
                "training: current record not loaded; will retry on this page"
            );
        }
        self.back_off(now);
        None
    }

    pub fn discovery(&self) -> Option<u8> {
        let (region, _) = self.owner?;
        (self.bound.is_none() && self.retry_count == 0 && self.offset > 0)
            .then(|| (self.offset * 100 / region.size).min(99) as u8)
    }

    // No writable address or user-provided field crosses this boundary.
    // Only the nine aligned i32s owned by this lead's training record may
    // change. Weight, weight progress, update stamp and header never do.
    pub fn commit(&mut self, region: Region, lead: Lead, before: Progress, after: Progress) -> bool {
        if self.owner != Some((region, lead)) || before.weight != after.weight || !after.valid(lead) {
            return false;
        }
        let Some(binding) = self.bound else { return false };
        if binding.read(region, lead, &mut self.buf) != Some(before) {
            return false;
        }
        let fields = |p: Progress| {
            [
                p.body,
                i32::from(p.level[0]) - 1,
                p.points[0],
                p.sessions[0],
                i32::from(p.level[1]) - 1,
                p.points[1],
                p.sessions[1],
                i32::from(p.level[2]) - 1,
                p.points[2],
            ]
        };
        // All are in the fixed record whose complete span was just checked.
        let old = fields(before);
        let new = fields(after);
        let mut completed = 0;
        for i in 0..FIELD.len() {
            if old[i] != new[i] && !binding.update(i, old[i], new[i]) {
                break;
            }
            completed += 1;
        }
        if completed == FIELD.len() && binding.read(region, lead, &mut self.buf) == Some(after) {
            return true;
        }
        if let Some(observed) = binding.read(region, lead, &mut self.buf) {
            let observed = fields(observed);
            for i in (0..completed).rev() {
                if old[i] != new[i] && observed[i] == new[i] {
                    binding.update(i, new[i], old[i]);
                }
            }
        }
        false
    }
}

impl Binding {
    fn update(self, slot: usize, from: i32, to: i32) -> bool {
        use std::sync::atomic::{AtomicI32, Ordering};
        let ptr = (self.record + FIELD[slot]) as *mut i32;
        // SAFETY: only during the non-yielding script callback on the
        // guest scheduler. resolve checked this live, naturally aligned,
        // writable object immediately before the batch. No calls into the
        // guest or other fibers can interleave here. Compare the old word
        // anyway; a changed word is never overwritten.
        unsafe { AtomicI32::from_ptr(ptr) }
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}
