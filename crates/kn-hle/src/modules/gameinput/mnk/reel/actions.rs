//! Read live reader/reel bindings, not a stopped camera (also true
//! in cars, cutscenes and other minigames). Layout: Series 1.0.2.1, corroborated
//! by ravana-input/game/stick.rs and ravana-title/sites.rs at 4077fd01.
//! All snapshots use Kestrel's fallible, in-process copy; no borrowed title data.

const GROUP_BYTES: usize = 0x790;
const SOURCE_BYTES: usize = 0x78;
const ACTION_BYTES: u64 = 352;
const LISTS: [usize; 2] = [0x0c, 0x1c];
const SOURCES: [u32; 2] = [0x3012, 0x3013];
// joaat("INPUT_MINIGAME_FISHING_RIGHT_AXIS_X" / "..._Y"). Not the single
// DOWN_ONLY action: casting and reeling are different gestures.
const REEL: [u32; 2] = [0x4fd4_e558, 0x95f2_f193];
// INPUT_GAME_MENU_RIGHT_AXIS_Y: a document's vertical text control.
// Menus, map and radial UI are gated separately by the input dispatcher.
const TEXT_Y: u32 = 0x60c6_5eb4;
const WANTED: [(usize, u32); 3] = [(0, REEL[0]), (1, REEL[1]), (1, TEXT_Y)];
type Links = [Option<Link>; WANTED.len()];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Target {
    #[default]
    Game,
    Reel,
    Text,
}

fn u32_at(bytes: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?))
}

fn pointer(bytes: &[u8], i: usize) -> Option<u64> {
    let p = u64::from_le_bytes(bytes.get(i..i + 8)?.try_into().ok()?);
    ((0x1_0000..(1 << 47)).contains(&p) && p & 7 == 0).then_some(p)
}

#[derive(Default)]
struct Reader(Vec<u8>);

impl Reader {
    fn read(&mut self, at: u64, len: usize) -> Option<&[u8]> {
        if at < 0x1_0000 || at.checked_add(len as u64)? > (1 << 47) {
            return None;
        }
        self.0.clear();
        (crate::vehicle::copy_out(at, len, &mut self.0) == len).then_some(&self.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Tables {
    values: u64,
    count: u32,
    sources: u64,
    groups: u32,
}

impl Tables {
    fn load(reader: &mut Reader, (values, sources): (u64, u64)) -> Option<Self> {
        let v = reader.read(values.checked_sub(4)?, 12)?;
        let count = u32_at(v, 0)?;
        let values = pointer(v, 4)?;
        let s = reader.read(sources, 16)?;
        let sources = pointer(s, 8)?;
        let groups = u32_at(s, 0)? & 0x0fff_ffff;
        // Bound discovery even if the tables are still being populated.
        (count > 0 && count <= 65_536 && (1..=256).contains(&groups)).then_some(Self {
            values,
            count,
            sources,
            groups,
        })
    }

    fn mapped(&self, r: &mut Reader, mapping: u64) -> Option<(u32, bool)> {
        let m = r.read(mapping + 0x18, 0x42 - 0x18)?;
        let index = u16::from_le_bytes([m[0], m[1]]);
        let live = m[0x41 - 0x18] == 1;
        if u32::from(index) >= self.count {
            return None;
        }
        let value = r.read(self.values + u64::from(index) * ACTION_BYTES + 0x128, 0x31)?;
        let enabled = value[0x30] & 2 != 0;
        Some((u32_at(value, 0)?, enabled && live))
    }
}

/// Cache the route, never a pointer to a transient mapping. Recheck source
/// identity, membership, input name, enabled bit and live bit on each sample.
#[derive(Clone, Copy)]
struct Link {
    occupied: u64,
    record: u64,
    list: usize,
    index: usize,
}

fn list_info(record: &[u8], offset: usize) -> Option<(u64, usize)> {
    let n = u32_at(record, offset)? as usize;
    (1..=256)
        .contains(&n)
        .then_some((pointer(record, offset + 4)?, n))
}

impl Link {
    fn active(&self, tables: Tables, r: &mut Reader, which: usize) -> Option<bool> {
        let (axis, wanted) = WANTED[which];
        if r.read(self.occupied, 1)?[0] >= 0x80 {
            return None;
        }
        let rec = r.read(self.record, 0x28)?;
        if u32_at(rec, 0)? != SOURCES[axis] {
            return None;
        }
        let (list, n) = list_info(rec, self.list)?;
        if self.index >= n {
            return None;
        }
        let mapping = pointer(r.read(list + self.index as u64 * 8, 8)?, 0)?;
        let (hash, on) = tables.mapped(r, mapping)?;
        (hash == wanted).then_some(on)
    }
}

fn discover(t: Tables, r: &mut Reader) -> Option<Links> {
    let mut links = [None; WANTED.len()];
    let mut found = [false; WANTED.len()];
    let mut group = [0; GROUP_BYTES];
    let mut entries = [0; 256 * 8];
    for i in 0..t.groups {
        let start = t.sources + u64::from(i) * GROUP_BYTES as u64;
        group.copy_from_slice(r.read(start, GROUP_BYTES)?);
        for slot in 0..16 {
            if group[slot] >= 0x80 {
                continue;
            }
            let offset = 16 + slot * SOURCE_BYTES;
            let rec = &group[offset..offset + SOURCE_BYTES];
            let id = u32_at(rec, 0)?;
            let Some(axis) = SOURCES.iter().position(|&s| s == id) else {
                continue;
            };
            for list in LISTS {
                let Some((address, n)) = list_info(rec, list) else {
                    continue;
                };
                entries[..n * 8].copy_from_slice(r.read(address, n * 8)?);
                for index in 0..n {
                    let Some(mapping) = pointer(&entries, index * 8) else {
                        continue;
                    };
                    if let Some((hash, live)) = t.mapped(r, mapping)
                        && let Some(which) = WANTED.iter().position(|&key| key == (axis, hash))
                    {
                        let link = Link {
                            occupied: start + slot as u64,
                            record: start + offset as u64,
                            list,
                            index,
                        };
                        if live || links[which].is_none() {
                            links[which] = Some(link);
                            found[which] = live;
                        }
                        // Fishing Y and text Y may share the same list.
                        if found.iter().all(|&on| on) {
                            return Some(links);
                        }
                    }
                }
            }
            // Do not stop on three dormant entries. Another record can
            // contain a live alias on the very same source.
        }
    }
    links.iter().any(Option::is_some).then_some(links)
}

#[derive(Default)]
pub(super) struct Detector {
    reader: Reader,
    links: Option<(Tables, Links)>,
    next: u64,
    last: u64,
    last_wheel: Option<u64>,
    last_discovery: u64,
    active: Target,
}

impl Detector {
    fn sample(&mut self, roots: (u64, u64), now: u64) -> Option<Target> {
        let t = Tables::load(&mut self.reader, roots)?;
        let links = match self.links.take() {
            Some((old, links)) if old == t => links,
            _ => {
                self.last_discovery = now;
                discover(t, &mut self.reader)?
            }
        };
        let mut on = [false; WANTED.len()];
        for (i, link) in links.iter().enumerate() {
            if let Some(link) = link {
                on[i] = link.active(t, &mut self.reader, i)?;
            }
        }
        self.links = Some((t, links));
        Some(if on[0] && on[1] {
            Target::Reel
        } else if on[2] {
            Target::Text
        } else {
            Target::Game
        })
    }

    /// No table walk per frame. A fresh wheel event bypasses the idle timer.
    pub(super) fn poll(&mut self, roots: (u64, u64), now: u64, scroll: bool) -> Target {
        // Opening or closing a reader can happen immediately after an
        // idle probe. Recheck the first notch before it goes to the D-pad.
        let first = scroll
            && self
                .last_wheel
                .is_none_or(|t| now.saturating_sub(t) >= 80_000);
        if scroll {
            self.last_wheel = Some(now);
        }
        let debounce = if self.links.is_some() { 8_000 } else { 80_000 };
        if first || now >= self.next || (scroll && now.saturating_sub(self.last) >= debounce) {
            // A dormant mapping can coexist with a newly live one on the same
            // source. Re-resolve on the next gesture, not on every packet.
            let age = now.saturating_sub(self.last_discovery);
            let missing = self
                .links
                .as_ref()
                .is_some_and(|(_, v)| v.iter().any(Option::is_none));
            let gesture_age = if missing { 80_000 } else { 500_000 };
            if (self.active == Target::Game && scroll && age >= gesture_age)
                || (missing && age >= 1_000_000)
            {
                self.links = None;
            }
            let cached = self.links.is_some();
            let mut result = self.sample(roots, now);
            // A rebind can recycle a list slot without moving the table.
            // Recover on this event instead of leaking its first notch.
            if cached && result.is_none() && self.links.is_none() {
                result = self.sample(roots, now);
            }
            self.active = result.unwrap_or_default();
            self.last = now;
            self.next = now.saturating_add(match result {
                Some(Target::Reel | Target::Text) => 20_000,
                Some(Target::Game) => 80_000,
                None => 750_000,
            });
        }
        self.active
    }

    pub(super) fn suspend(&mut self) {
        self.active = Target::Game;
        self.last_wheel = None;
        self.next = 0;
    }
}

#[cfg(test)]
mod tests;
