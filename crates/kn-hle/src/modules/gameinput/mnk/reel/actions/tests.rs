use super::*;

// A self-contained mock input table. Noncontiguous source slots, two
// distinct list fields, and a null entry before each real mapping.
#[repr(align(8))]
struct Fixture([u8; 0x1800]);
const GROUP: usize = 0x100;
const INPUTS: usize = 0x900;
const RECORD: [usize; 2] = [GROUP + 16 + 120, GROUP + 16 + 15 * 120];
const MAP: [usize; 2] = [0xe00, 0xf00];
const LIST: [usize; 2] = [0x1200, 0x1300];
const SLOT: [usize; 2] = [2, 0];

impl Fixture {
    fn roots(&self) -> (u64, u64) {
        let base = self.0.as_ptr() as u64;
        (base + 8, base + 24)
    }

    fn write(&mut self, at: usize, v: u32) {
        self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn link(&mut self, at: usize, to: usize) {
        let p = self.0.as_ptr() as u64 + to as u64;
        self.0[at..at + 8].copy_from_slice(&p.to_le_bytes());
    }

    fn new() -> Box<Self> {
        let mut f = Box::new(Self([0; 0x1800]));
        f.write(4, 3);
        f.link(8, INPUTS);
        f.write(24, 0xc000_0001);
        f.link(32, GROUP);
        f.0[GROUP..GROUP + 16].fill(0xff);
        f.0[GROUP + 1] = 0;
        f.0[GROUP + 15] = 3;
        for a in 0..2 {
            f.write(RECORD[a], 0x3012 + a as u32);
            f.write(RECORD[a] + LISTS[a], 2);
            f.link(RECORD[a] + LISTS[a] + 4, LIST[a]);
            f.link(LIST[a] + 8, MAP[a]);
            f.write(MAP[a] + 0x18, SLOT[a] as u32);
            f.0[MAP[a] + 0x41] = 1;
            f.write(INPUTS + SLOT[a] * 352 + 0x128, REEL[a]);
            f.0[INPUTS + SLOT[a] * 352 + 0x158] = 0x82;
        }
        f
    }
}

#[test]
fn reel_names_are_the_two_fishing_axes_only() {
    fn name_hash(name: &str) -> u32 {
        let mut h = 0u32;
        for c in name.bytes() {
            h = h.wrapping_add(u32::from(c.to_ascii_lowercase()));
            h = h.wrapping_add(h << 10);
            h ^= h >> 6;
        }
        h = h.wrapping_add(h << 3);
        h ^= h >> 11;
        h.wrapping_add(h << 15)
    }
    assert_eq!(
        REEL,
        [
            "INPUT_MINIGAME_FISHING_RIGHT_AXIS_X",
            "INPUT_MINIGAME_FISHING_RIGHT_AXIS_Y"
        ]
        .map(name_hash)
    );
    assert!(!REEL.contains(&name_hash("INPUT_MINIGAME_FISHING_RIGHT_AXIS_DOWN_ONLY")));
    assert_eq!(TEXT_Y, name_hash("INPUT_GAME_MENU_RIGHT_AXIS_Y"));
}

#[test]
fn reading_uses_a_live_vertical_action_and_does_not_require_fishing() {
    let mut f = Fixture::new();
    let mut d = Detector::default();
    let roots = f.roots();
    f.write(INPUTS + 0x128, TEXT_Y);
    f.0[GROUP + 1] = 0xff; // the reader does not need a horizontal axis
    assert_eq!(d.poll(roots, 0, false), Target::Text);
    f.0[MAP[1] + 0x41] = 0;
    assert_eq!(d.poll(roots, 20_000, false), Target::Game);
    f.0[MAP[1] + 0x41] = 1;
    assert_eq!(d.poll(roots, 40_000, true), Target::Text);
    f.0[INPUTS + 0x158] = 0;
    assert_eq!(d.poll(roots, 60_000, false), Target::Game);
    f.0[INPUTS + 0x158] = 2;
    f.write(INPUTS + 0x128, 0xd204_7988); // ordinary look Y
    assert_eq!(d.poll(roots, 90_000, true), Target::Game);
    f.write(INPUTS + 0x128, TEXT_Y);
    f.write(RECORD[1], SOURCES[0]); // same name on X must never claim scroll
    assert_eq!(d.poll(roots, 1_000_000, true), Target::Game);
}

#[test]
fn reel_and_text_can_share_one_source_list_but_only_one_owns_the_wheel() {
    let mut f = Fixture::new();
    let mut d = Detector::default();
    let roots = f.roots();
    f.link(LIST[1], 0x1000);
    f.write(0x1000 + 0x18, 1);
    f.0[0x1000 + 0x41] = 1;
    f.write(INPUTS + 352 + 0x128, TEXT_Y);
    f.0[INPUTS + 352 + 0x158] = 2;
    assert_eq!(d.poll(roots, 0, true), Target::Reel);
    f.0[MAP[0] + 0x41] = 0;
    assert_eq!(d.poll(roots, 22_000, false), Target::Text);
    f.0[0x1000 + 0x41] = 0;
    assert_eq!(d.poll(roots, 44_000, false), Target::Game);
    f.0[MAP[0] + 0x41] = 1;
    assert_eq!(d.poll(roots, 56_000, true), Target::Reel);
}

#[test]
fn dormant_vertical_binding_cannot_hide_a_live_reader_in_a_later_slot() {
    let mut f = Fixture::new();
    let mut d = Detector::default();
    f.0[MAP[0] + 0x41] = 0;
    f.write(INPUTS + 352 + 0x128, TEXT_Y);
    f.0[INPUTS + 352 + 0x158] = 2;
    // First Y source has the reel axis and a dormant text alias.
    let early = GROUP + 16 + 2 * SOURCE_BYTES;
    f.0[GROUP + 2] = 1;
    f.write(early, SOURCES[1]);
    f.write(early + LISTS[0], 2);
    f.link(early + LISTS[0] + 4, 0x1400);
    f.link(0x1400, MAP[1]);
    f.link(0x1408, 0x1000);
    f.write(0x1000 + 0x18, 1);
    // Later Y source is the only live alias for the same value.
    f.link(LIST[1], 0x1100);
    f.write(0x1100 + 0x18, 1);
    f.0[0x1100 + 0x41] = 1;
    assert_eq!(d.poll(f.roots(), 0, true), Target::Text);
    f.0[0x1100 + 0x41] = 0;
    assert_eq!(d.poll(f.roots(), 20_000, false), Target::Game);
}

#[test]
fn first_notch_after_open_or_close_beats_idle_debounce() {
    let mut f = Fixture::new();
    let mut d = Detector::default();
    f.write(INPUTS + 0x128, TEXT_Y);
    f.0[MAP[1] + 0x41] = 0;
    assert_eq!(d.poll(f.roots(), 0, false), Target::Game);
    f.0[MAP[1] + 0x41] = 1;
    assert_eq!(d.poll(f.roots(), 1, true), Target::Text);
    assert_eq!(d.poll(f.roots(), 100_000, false), Target::Text);
    f.0[MAP[1] + 0x41] = 0;
    assert_eq!(d.poll(f.roots(), 100_001, true), Target::Game);
}

#[test]
fn only_two_enabled_live_axes_own_the_wheel_and_refresh_on_scroll() {
    let mut f = Fixture::new();
    let mut d = Detector::default();
    let roots = f.roots();
    f.0[MAP[0] + 0x41] = 0;
    assert_eq!(d.poll(roots, 100_000, false), Target::Game);
    f.0[MAP[0] + 0x41] = 1;
    assert_eq!(d.poll(roots, 111_000, true), Target::Reel); // don't wait for the idle timer
    f.0[INPUTS + 0x158] = 0x80;
    assert_eq!(d.poll(roots, 131_000, false), Target::Game);
    f.0[INPUTS + 0x158] = 2;
    assert_eq!(d.poll(roots, 212_000, false), Target::Reel);
    d.suspend();
    f.0[MAP[1] + 0x41] = 0;
    assert_eq!(d.poll(roots, 212_001, false), Target::Game);
}

#[test]
fn invalidated_cached_paths_never_claim_scroll() {
    for change in 0..12 {
        let mut f = Fixture::new();
        let roots = f.roots();
        let mut d = Detector::default();
        assert_eq!(d.poll(roots, 0, false), Target::Reel);
        match change {
            0 => f.write(RECORD[1], 0x3012), // duplicate X, missing Y
            1 => f.0[GROUP + 15] = 0xff,
            2 => f.write(INPUTS + 0x128, 0x64d0_4418), // cast only
            3 => f.write(RECORD[0] + 0x0c, 257),
            4 => f.write(4, 2), // index 2 no longer in range
            5 => f.write(24, 0xffff_ffff),
            6 => f.0[LIST[0] + 8..LIST[0] + 16].fill(0),
            7 => f.write(MAP[0] + 0x18, 7),
            8 => f.link(RECORD[0] + 0x10, LIST[1]),
            9 => f.link(32, GROUP + 1),
            10 => f.0[MAP[1] + 0x41] = 2,
            11 => f.write(RECORD[1] + 0x1c, 1),
            _ => unreachable!(),
        }
        assert_eq!(
            d.poll(roots, 22_000, false),
            Target::Game,
            "stale path {change}"
        );
        assert_eq!(
            d.poll(roots, 1_000_000, true),
            Target::Game,
            "rediscovery {change}"
        );
    }
}

#[test]
fn invalid_or_relocated_tables_fail_closed_and_recover() {
    let mut d = Detector::default();
    let f = Fixture::new();
    let mut other = Fixture::new();
    assert_eq!(d.poll((0, 0), 0, true), Target::Game);
    assert_eq!(d.poll((u64::MAX, u64::MAX), 1_000_000, true), Target::Game);
    assert_eq!(d.poll(f.roots(), 2_000_000, true), Target::Reel);
    other.0[MAP[1] + 0x41] = 0;
    assert_eq!(d.poll(other.roots(), 2_020_000, true), Target::Game);
    other.0[MAP[1] + 0x41] = 1;
    assert_eq!(d.poll(other.roots(), 2_050_000, true), Target::Reel);
}

#[test]
fn reordering_a_list_never_loses_the_first_down_tick() {
    let mut f = Fixture::new();
    let mut d = Detector::default();
    assert_eq!(d.poll(f.roots(), 0, false), Target::Reel);
    f.link(LIST[0], MAP[0]);
    f.0[LIST[0] + 8..LIST[0] + 16].fill(0);
    assert_eq!(d.poll(f.roots(), 10_000, true), Target::Reel);
}
