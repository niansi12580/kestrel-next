//! No game, SDK, disk save or external process is needed. The guest
//! backing store for integration tests is this test's own Vec allocation.
use super::*;
use crate::story::bridge::{Bridge, Deck, Support};
use crate::story::catalog::TRAINING_TAB;
use crate::story::engine::{Engine, without};
use crate::story::native::{Args, Op, Point};
use std::cell::{Cell, RefCell};
use std::sync::Arc;

const PED: Entity = Entity(0x1234_5678_9abc, 0x9876_5432);
const MAP_TYPE: u64 = 0x1111_2222_3333_4000;
const OBJECT: usize = 512;
const DATA: usize = OBJECT + 8;
const FORMS: [u32; 3] = [2, 3, 1];

#[test]
fn all_144_regular_and_special_combinations_are_idempotent_and_bounded() {
    let mut count = 0;
    for lead in [Lead::Jason, Lead::Lucia] {
        for strength in 1..=if lead == Lead::Lucia { 5 } else { 4 } {
            for cardio in 1..=4 {
                for focus in 1..=4 {
                    let mut old = Readout::sample(PED).snap;
                    old.actor.lead = lead;
                    old.data.level = [strength, cardio, focus];
                    old.data.body = if strength == 5 {
                        16
                    } else {
                        4 * i32::from(strength - 1) + 1
                    };
                    if strength == 5 {
                        old.rank[3] = 100;
                    }
                    let new = old.plan([4; 3]).unwrap();
                    count += 1;
                    assert_eq!(new.data.level, [strength.max(4), 4, 4]);
                    assert_eq!(
                        new.rank[..3],
                        [
                            80 + 10 * (4 - i32::from(strength.min(4))),
                            90 + 10 * (4 - i32::from(cardio)),
                            60
                        ]
                    );
                    assert_eq!(new.plan([4; 3]), Some(new));
                    assert_eq!(new.restore_floor(new), Some(new));
                    assert_eq!(old.plan([0; 3]), Some(old));
                    for i in 0..3 {
                        assert_eq!(
                            new.data.points[i],
                            if old.data.level[i] >= 4 {
                                old.data.points[i]
                            } else {
                                0
                            }
                        );
                    }
                    if strength == 5 {
                        assert_eq!(new.data.body, 16);
                        assert_eq!(new.rank[3], 100);
                        assert_eq!(new.plan([1, 0, 0]), Some(new));
                    }
                }
            }
        }
    }
    assert_eq!(count, 144);
}

#[test]
fn edits_are_per_skill_and_invalid_reward_never_wraps() {
    let old = Readout::sample(PED).snap;
    let new = old.plan([0, 1, 0]).unwrap();
    assert_eq!(new.data.level, [2, 1, 1]);
    assert_eq!(new.rank, [80, 70, 60, 60]);
    assert_eq!(new.data.points, [45, 0, 12]);
    assert_eq!(new.data.sessions, [2, 0]);
    assert_eq!(new.data.body, old.data.body);
    let mut v = old;
    v.rank[0] = 998;
    assert!(v.plan([4, 0, 0]).is_none());
    v.rank[0] = 1;
    assert!(v.plan([1, 0, 0]).is_none());
    assert!(old.plan([5, 0, 0]).is_none());
    for lead in [Lead::Jason, Lead::Lucia] {
        for i in 0..3 {
            let mut id = lead.stat(i);
            assert!(known_stat(id));
            id[0] ^= 1;
            assert!(!known_stat(id));
        }
    }
}

#[test]
fn training_dependencies_do_not_disarm_ordinary_story_tools() {
    for op in [
        Op::ViPlayerCharacter,
        Op::GetPlayerIndex,
        Op::CharacterId,
        Op::CharacterRank,
        Op::SetCharacterRank,
        Op::GetAttributeRank,
        Op::SetAttributeBaseRank,
        Op::StatIdGetInt,
        Op::StatIdValid,
        Op::StatIdSetInt,
    ] {
        let mut support = Support::default();
        assert!(without(&mut support, op));
        assert!(support.has(God) && support.has(Focus) && support.has(Heal) && support.has(Strength));
        assert!(
            super::super::catalog::TRAINING_TOOLS
                .iter()
                .all(|t| !support.has(*t))
        );
    }
    let mut ids: Vec<_> = Op::ALL.iter().map(|&x| x as u64).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), Op::ALL.len());
    assert_eq!(ids.len(), 103);
}

// The synthetic roster has the same layout contract as the guest. Never
// touch the running game's frame data or search the host's address space.
fn set_word(b: &mut [u64], at: usize, n: u32) {
    assert_eq!(at % 4, 0);
    let shift = (at % 8) * 8;
    let slot = &mut b[at / 8];
    *slot = (*slot & !(0xffff_ffff << shift)) | (u64::from(n) << shift);
}
fn get_word(b: &[u64], at: usize) -> u32 {
    (b[at / 8] >> ((at % 8) * 8)) as u32
}
fn actor_map(b: &mut [u64], base: usize, lead: Lead) {
    let owner = base + 160;
    let object = base + OBJECT;
    let p = b.as_ptr() as u64;
    b[base / 8] = MAP_TYPE;
    set_word(b, base + 8, 1);
    set_word(b, base + 12, 2);
    b[base / 8 + 2] = 24;
    b[base / 8 + 6] = u64::from(lead.key());
    b[base / 8 + 7] = p + owner as u64;
    set_word(b, owner + 12, lead.key());
    set_word(b, owner + 16, lead as u32);
    set_word(b, owner + 20, lead.scope());
    b[(owner + 80) / 8] = p + object as u64;
    let data = object + 8;
    for (i, value) in [
        lead.key(),
        5,
        1,
        77,
        0x3f80_0000,
        FORMS[0] - 1,
        45,
        2,
        FORMS[1] - 1,
        7,
        0,
        FORMS[2] - 1,
        12,
        20261222,
    ]
    .into_iter()
    .enumerate()
    {
        set_word(b, data + i * 4, value);
    }
}
fn storage(n: usize) -> (Vec<u64>, Region) {
    let mut b = vec![0; n / 8];
    actor_map(&mut b, 0, Lead::Jason);
    let r = Region::fixture(&mut b, MAP_TYPE as usize);
    (b, r)
}

#[test]
fn roster_rejects_wrong_scope_owners_levels_and_dangling_slots() {
    for (offset, value) in [
        (0, 5),
        (8, 3),
        (12, 257),
        (16, 16),
        (48, 0),
        (160 + 12, 3),
        (160 + 16, 1),
        (160 + 20, 0),
        (DATA, 0),
        (DATA + 4, 17),
        (DATA + 8, 4),
        (DATA + 20, 4),
        (DATA + 28, 4),
        (DATA + 36, u32::MAX),
        (DATA + 44, 4),
    ] {
        let (mut b, r) = storage(8192);
        set_word(&mut b, offset, value);
        let mut db = roster::Roster::default();
        assert!(
            db.read(r, Lead::Jason, Instant::now(), true).is_none(),
            "{offset}"
        );
    }
    for address in [0, u64::MAX, 17] {
        let (mut b, r) = storage(8192);
        b[7] = address;
        let mut db = roster::Roster::default();
        assert_eq!(db.read(r, Lead::Jason, Instant::now(), true), None);
    }
}

#[test]
fn unique_binding_only_after_last_chunk_and_old_snapshot_required() {
    let now = Instant::now();
    let (mut b, r) = storage(1024 * 1024);
    let mut db = roster::Roster::default();
    assert_eq!(db.read(r, Lead::Jason, now, false), None);
    assert_eq!(db.read(r, Lead::Jason, now, true), None);
    assert_eq!(db.read(r, Lead::Jason, now, true), None);
    let first = db
        .read(r, Lead::Jason, now + Duration::from_millis(20), true)
        .unwrap();
    assert_eq!(first.level, [2, 3, 1]);
    let mut newer = first;
    newer.level[1] = 4;
    set_word(&mut b, DATA + 36, 15);
    let before = b.clone();
    assert!(!db.commit(r, Lead::Jason, first, newer));
    assert_eq!(b, before);
    set_word(&mut b, DATA + 36, 7);
    assert!(db.commit(r, Lead::Jason, first, newer));
    assert_eq!(get_word(&b, DATA + 32), 3);
    assert!(db.commit(r, Lead::Jason, newer, first));
    let serial = db.serial;
    set_word(&mut b, 160 + 20, 0);
    assert!(db.read(r, Lead::Jason, now, false).is_none());
    assert_ne!(serial, db.serial);
    assert!(!db.commit(r, Lead::Jason, first, newer));
}

#[test]
fn two_distinct_owners_for_the_same_lead_never_become_an_edit_target() {
    let now = Instant::now();
    let (mut b, r) = storage(1024 * 1024);
    actor_map(&mut b, 512 * 1024, Lead::Jason);
    let mut db = roster::Roster::default();
    assert!(db.read(r, Lead::Jason, now, true).is_none());
    assert!(
        db.read(r, Lead::Jason, now + Duration::from_millis(16), true)
            .is_none()
    );
    assert!(
        db.read(r, Lead::Jason, now + Duration::from_millis(32), true)
            .is_none()
    );
    assert_eq!(b[0], MAP_TYPE);
}

struct Mock {
    memory: Region,
    lead: Cell<Lead>,
    online: Cell<bool>,
    looking: Cell<usize>,
    saved: Cell<[i32; 4]>,
    live: Cell<[i32; 4]>,
    levels: Cell<[i32; 3]>,
    fail_rank: Cell<Option<usize>>,
    fail_stat: Cell<bool>,
    no_stat: Cell<bool>,
    writes: RefCell<Vec<(usize, i32)>>,
    ready: Cell<bool>,
}
impl Mock {
    fn new(memory: Region) -> Self {
        Self {
            memory,
            lead: Cell::new(Lead::Jason),
            online: Cell::new(false),
            looking: Cell::new(0),
            saved: Cell::new([80, 90, 60, 60]),
            live: Cell::new([80, 90, 60, 60]),
            levels: Cell::new([1, 2, 0]),
            fail_rank: Cell::default(),
            fail_stat: Cell::new(false),
            no_stat: Cell::new(false),
            writes: RefCell::default(),
            ready: Cell::new(true),
        }
    }
}

impl Game for Mock {
    fn invoke(&self, id: Op, args: &Args) -> [u64; 2] {
        use Op::*;
        let a = args.cells();
        let lead = self.lead.get();
        let rank = |id: u64| RANK.iter().position(|x| *x == id as i32).unwrap();
        let value = match id {
            IsPlayerOnline => return [u64::from(self.online.get()), 0],
            IsScreenFadedIn => i32::from(self.ready.get()),
            PlayerPedId => return [PED.0, PED.1],
            DoesEntityExist => 1,
            ViPlayerCharacter => {
                assert_eq!(a, &[0]);
                return [u64::from(lead.key()), 0];
            }
            CharacterId => {
                assert_eq!(a, &[u64::from(lead.key())]);
                7
            }
            CharacterRank => {
                assert_eq!(a[0], 7);
                self.saved.get()[rank(a[1])]
            }
            GetAttributeRank => {
                assert_eq!(&a[..2], &[PED.0, PED.1]);
                self.live.get()[rank(a[2])]
            }
            SetCharacterRank | SetAttributeBaseRank => {
                assert!(!self.online.get() && self.ready.get());
                let cell = if id == SetCharacterRank {
                    assert_eq!(a[0], 7);
                    &self.saved
                } else {
                    assert_eq!(&a[..2], &[PED.0, PED.1]);
                    &self.live
                };
                let n = rank(a[a.len() - 2]);
                let mut data = cell.get();
                let val = *a.last().unwrap() as i32;
                if self.fail_rank.get() != Some(n) {
                    data[n] = val;
                    cell.set(data);
                }
                self.writes.borrow_mut().push((n, val));
                0
            }
            _ => 0,
        };
        [u64::from(value as u32), 0]
    }
    fn fitness_region(&self) -> Option<Region> {
        self.looking.set(self.looking.get() + 1);
        Some(self.memory)
    }
    fn fitness_stat(&self, id: [u32; 4], set: Option<i32>) -> Option<i32> {
        if self.no_stat.get() {
            return None;
        }
        let n = (0..3).find(|&i| id == self.lead.get().stat(i)).unwrap();
        let mut levels = self.levels.get();
        if let Some(v) = set {
            if self.fail_stat.get() && n == 1 {
                return None;
            }
            levels[n] = v;
            self.levels.set(levels);
        }
        Some(levels[n])
    }
    fn peds(&self, _: &mut [Entity]) -> usize {
        0
    }
    fn spawn(&self, _: u64, _: Point, _: f32) -> bool {
        false
    }
    fn give(&self, _: Entity, _: u32) -> bool {
        false
    }
    fn cash(&self) -> bool {
        false
    }
    fn ground(&self, _: Point) -> Option<f32> {
        None
    }
}

struct Lab {
    bytes: Vec<u64>,
    g: Mock,
    engine: Engine,
    bridge: Arc<Bridge>,
    deck: Deck,
    now: Instant,
}
impl Lab {
    fn using(bridge: Bridge) -> Self {
        let (mut bytes, region) = storage(8192);
        actor_map(&mut bytes, 2048, Lead::Lucia);
        let bridge = Arc::new(bridge);
        let deck = Deck::fixture(bridge.clone());
        let mut lab = Self {
            bytes,
            g: Mock::new(region),
            engine: Engine::default(),
            bridge,
            deck,
            now: Instant::now(),
        };
        lab.step(true);
        assert_eq!(lab.g.looking.get(), 0);
        lab.deck.trigger(TrainingPage);
        lab.step(true);
        assert_eq!(lab.deck.current(Group), TRAINING_TAB);
        assert!(lab.engine.training_view_for_test().is_some());
        lab
    }
    fn new() -> Self {
        Self::using(Bridge::default())
    }
    fn step(&mut self, menu: bool) {
        self.now += Duration::from_millis(30);
        self.engine
            .tick(&self.g, &self.bridge, Support::default(), true, menu, self.now);
    }
    fn press(&mut self, t: Tool) {
        self.deck.trigger_at(t, self.now);
        self.step(true);
    }
    fn confirm(&mut self, t: Tool) {
        self.press(t);
        self.press(t);
    }
    fn data(&self) -> Progress {
        self.engine.training_view_for_test().unwrap().snap.data
    }
    fn locked(&self) -> bool {
        self.engine.training_view_for_test().is_some_and(|v| v.locked)
    }
}

#[test]
fn one_click_requires_confirmation_changes_only_the_current_lead_and_can_undo() {
    let mut lab = Lab::new();
    let bytes = lab.bytes.clone();
    lab.press(TrainMax);
    assert_eq!(bytes, lab.bytes);
    assert!(lab.g.writes.borrow().is_empty());
    lab.press(TrainMax);
    assert_eq!(lab.data().level, [4, 4, 4]);
    assert_eq!(lab.data().points, [0; 3]);
    assert_eq!(lab.g.saved.get(), [100, 100, 60, 100]);
    assert_eq!(lab.g.live.get(), lab.g.saved.get());
    assert_eq!(lab.g.levels.get(), [3; 3]);
    assert_eq!(lab.bytes[256..], bytes[256..]);
    for offset in [8, 12, 16, 52] {
        assert_eq!(
            get_word(&lab.bytes, DATA + offset),
            get_word(&bytes, DATA + offset)
        );
    }
    let count = lab.g.writes.borrow().len();
    lab.confirm(TrainMax);
    assert_eq!(lab.g.writes.borrow().len(), count);
    lab.confirm(TrainUndo);
    assert_eq!(lab.bytes, bytes);
    assert_eq!(lab.g.saved.get(), [80, 90, 60, 60]);
    assert_eq!(lab.g.live.get(), lab.g.saved.get());
    assert_eq!(lab.g.levels.get(), [1, 2, 0]);
}

#[test]
fn grade_selection_and_capacity_are_two_separate_confirmed_edits() {
    let mut lab = Lab::new();
    lab.deck.apply(TrainCardio, 4);
    lab.deck.apply(TrainFocus, 2);
    lab.step(true);
    assert_eq!(lab.g.saved.get(), [80, 90, 60, 60]);
    lab.confirm(TrainApply);
    assert_eq!(lab.data().level, [2, 4, 2]);
    assert_eq!(lab.data().points, [45, 0, 0]);
    assert_eq!(lab.data().sessions, [2, 0]);
    assert_eq!(lab.g.saved.get(), [80, 100, 60, 60]);
    assert_eq!(lab.deck.current(TrainCardio), 0);
    let before = lab.bytes.clone();
    lab.confirm(TrainCapacity);
    assert_eq!(lab.g.saved.get(), [80, 100, 100, 60]);
    assert_eq!(lab.g.live.get(), lab.g.saved.get());
    assert_eq!(lab.bytes, before);
    lab.confirm(TrainUndo);
    assert_eq!(lab.g.saved.get(), [80, 100, 60, 60]);
}

#[test]
fn failed_rank_or_stat_transaction_restores_progress_and_preceding_rewards() {
    for rank in [true, false] {
        let mut lab = Lab::new();
        let before = lab.bytes.clone();
        lab.g.fail_rank.set(rank.then_some(1));
        lab.g.fail_stat.set(!rank);
        lab.confirm(TrainMax);
        assert_eq!(lab.bytes, before);
        assert_eq!(lab.g.saved.get(), [80, 90, 60, 60]);
        assert_eq!(lab.g.live.get(), lab.g.saved.get());
        assert_eq!(lab.g.levels.get(), [1, 2, 0]);
        assert_eq!(
            lab.deck.snapshot().row(TrainMax, None).0,
            Reply::RolledBack.text()
        );
    }
}

#[test]
fn buffed_rank_rejects_only_the_edit_and_missing_stat_is_not_claimed_as_verified() {
    let mut lab = Lab::new();
    let bytes = lab.bytes.clone();
    lab.g.live.set([90, 90, 60, 60]);
    lab.confirm(TrainMax);
    assert_eq!(bytes, lab.bytes);
    assert_eq!(
        lab.deck.snapshot().row(TrainMax, None).0,
        Reply::RankConflict.text()
    );
    lab.g.live.set(lab.g.saved.get());
    lab.g.no_stat.set(true);
    lab.step(true);
    lab.confirm(TrainMax);
    assert_eq!(lab.data().level, [4, 4, 4]);
    assert_eq!(
        lab.deck.snapshot().row(TrainMax, None).0,
        Reply::PartialStat.text()
    );
}

#[test]
fn role_change_even_with_the_same_ped_invalidates_confirmations_and_undo() {
    let mut lab = Lab::new();
    let orig = lab.bytes.clone();
    lab.press(TrainMax);
    lab.g.lead.set(Lead::Lucia);
    lab.press(TrainMax);
    assert_eq!(lab.bytes, orig);
    lab.confirm(TrainMax);
    assert_eq!(lab.g.live.get(), [100, 100, 60, 90]);
    assert_eq!(&lab.bytes[..256], &orig[..256]);
    assert!(lab.engine.training_view_for_test().unwrap().undo);
    set_word(&mut lab.bytes, 2048 + DATA + 48, 1);
    lab.now += Duration::from_secs(1);
    lab.step(true);
    assert!(!lab.engine.training_view_for_test().unwrap().undo);
    lab.confirm(TrainUndo);
    assert_eq!(lab.data().level, [4, 4, 4]);
}

#[test]
fn close_page_online_transition_and_expired_confirmation_cannot_write() {
    for mode in 0..4 {
        let mut lab = Lab::new();
        let orig = lab.bytes.clone();
        lab.press(TrainMax);
        if mode == 0 {
            lab.now += Duration::from_secs(4);
            lab.step(true);
        }
        lab.deck.trigger_at(TrainMax, lab.now);
        if mode == 1 {
            lab.g.online.set(true);
        }
        if mode == 2 {
            lab.g.ready.set(false);
        }
        lab.step(mode != 3);
        assert_eq!(lab.bytes, orig);
        assert!(lab.g.writes.borrow().is_empty());
        lab.g.online.set(false);
        lab.g.ready.set(true);
        lab.step(true);
        assert_eq!(lab.bytes, orig);
    }
}

#[test]
fn floor_is_monotonic_and_does_not_repeat_rewards_or_follow_a_different_actor() {
    let mut lab = Lab::new();
    lab.confirm(TrainHold);
    assert!(lab.locked());
    set_word(&mut lab.bytes, DATA + 32, 3);
    lab.g.saved.set([80, 100, 60, 60]);
    lab.g.live.set(lab.g.saved.get());
    lab.now += Duration::from_secs(1);
    lab.step(false);
    assert_eq!(lab.data().level, [2, 4, 1]);
    set_word(&mut lab.bytes, DATA + 32, 2);
    lab.g.levels.set([1, 2, 0]);
    lab.now += Duration::from_secs(1);
    lab.step(false);
    assert_eq!(lab.data().level, [2, 4, 1]);
    assert_eq!(lab.g.saved.get(), [80, 100, 60, 60]);
    set_word(&mut lab.bytes, DATA + 32, 2);
    lab.g.saved.set([80, 90, 60, 60]);
    lab.g.live.set(lab.g.saved.get());
    lab.now += Duration::from_secs(1);
    lab.step(false);
    assert_eq!(lab.g.saved.get(), [80, 100, 60, 60]);
    let writes = lab.g.writes.borrow().len();
    lab.now += Duration::from_secs(2);
    lab.step(false);
    assert_eq!(writes, lab.g.writes.borrow().len());
    let before = lab.bytes.clone();
    lab.g.lead.set(Lead::Lucia);
    lab.now += Duration::from_secs(1);
    lab.step(false);
    assert!(!lab.locked());
    assert_eq!(lab.bytes, before);
}

#[test]
fn release_and_reset_drop_the_training_floor_and_restore_idle_cost() {
    for action in [TrainHold, Reset] {
        let mut lab = Lab::new();
        lab.confirm(TrainHold);
        assert!(lab.locked());
        lab.press(action);
        assert!(!lab.locked());
        let calls = lab.g.looking.get();
        for _ in 0..120 {
            lab.step(false);
        }
        assert_eq!(calls, lab.g.looking.get());
    }
}

#[test]
fn only_training_page_reads_data_and_switching_tabs_cancels_queued_edits() {
    let mut lab = Lab::new();
    let before = lab.bytes.clone();
    lab.press(TrainMax);
    lab.deck.trigger_at(TrainMax, lab.now);
    lab.deck.show_story(false);
    lab.step(true);
    let reads = lab.g.looking.get();
    for _ in 0..40 {
        lab.step(true);
    }
    assert_eq!(reads, lab.g.looking.get());
    assert_eq!(before, lab.bytes);
    assert_eq!(lab.g.saved.get(), [80, 90, 60, 60]);
    lab.deck.show_story(true);
    lab.step(true);
    assert_eq!(lab.data().level, [2, 3, 1]);
}

#[test]
fn simple_pause_suspends_and_a_character_fade_releases_level_lock() {
    let mut lab = Lab::new();
    lab.confirm(TrainHold);
    lab.now += Duration::from_secs(1);
    let calls = lab.g.looking.get();
    lab.engine
        .tick(&lab.g, &lab.bridge, Support::default(), false, false, lab.now);
    assert_eq!(lab.g.looking.get(), calls);
    lab.step(true);
    assert!(lab.locked());
    lab.g.ready.set(false);
    lab.step(true);
    lab.g.ready.set(true);
    lab.step(true);
    assert!(!lab.locked());
}

#[test]
fn special_fifth_tier_never_repeatedly_clears_legitimate_fourth_tier_workouts() {
    let mut lucia = Readout::sample(PED).snap;
    lucia.actor.lead = Lead::Lucia;
    lucia.data.level = [4, 4, 4];
    lucia.data.body = 13;
    let mut special = lucia;
    special.data.level[0] = 5;
    special.rank[3] = 100;
    special.data.body = 16;
    assert_eq!(lucia.restore_floor(special), Some(lucia));
}

#[test]
fn failed_confirmation_actor_change_and_missing_save_are_non_mutating() {
    let root = std::env::temp_dir().join(format!("kn-no-training-save-{}", std::process::id()));
    assert!(!root.exists());
    let mut lab = Lab::using(Bridge::new(root.clone()));
    let before = lab.bytes.clone();
    lab.confirm(TrainMax);
    for _ in 0..80 {
        if !lab.deck.snapshot().backing_up() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
        lab.step(true);
    }
    lab.step(true);
    assert_eq!(lab.bytes, before);
    assert!(lab.g.writes.borrow().is_empty());
    assert!(!lab.deck.snapshot().backed_up());
    assert!(!root.exists());
}

#[cfg(feature = "diagnostics")]
#[test]
#[ignore = "needs a known copy in a private scratch directory, never the live save"]
fn training_verified_copy_before_each_edit() {
    let base = std::env::temp_dir().canonicalize().unwrap();
    let root = base.join("training-copy-fixture");
    assert_eq!(root.canonicalize().unwrap(), root);
    assert_eq!(
        std::fs::read(root.join("fixture-only")).unwrap(),
        b"local test copy"
    );
    let mut lab = Lab::using(Bridge::new(root.clone()));
    let snapshots = || {
        std::fs::read_dir(root.join("save-backups"))
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|e| e.path().join("BLAKE3SUMS.txt").is_file())
            .count()
    };
    let settle = |lab: &mut Lab| {
        let until = Instant::now() + Duration::from_secs(6);
        while lab.deck.snapshot().backing_up() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
            lab.now = Instant::now();
            lab.step(true);
        }
        lab.step(true);
    };
    let start = lab.bytes.clone();
    lab.deck.apply(TrainPower, 4);
    lab.press(TrainApply);
    assert_eq!(snapshots(), 0);
    lab.deck.trigger_at(TrainApply, lab.now);
    assert!(lab.deck.snapshot().backing_up());
    assert_eq!(lab.bytes, start);
    settle(&mut lab);
    assert_eq!(snapshots(), 1);
    assert_eq!(lab.data().level, [4, 3, 1]);
    assert_eq!(lab.g.live.get(), [100, 90, 60, 100]);
    lab.press(TrainUndo);
    lab.deck.trigger_at(TrainUndo, lab.now);
    assert!(lab.deck.snapshot().backing_up());
    settle(&mut lab);
    assert_eq!(snapshots(), 2);
    assert_eq!(lab.bytes, start);
    assert_eq!(lab.g.live.get(), [80, 90, 60, 60]);
    lab.press(TrainMax);
    lab.deck.trigger_at(TrainMax, lab.now);
    assert!(lab.deck.snapshot().backing_up());
    lab.g.lead.set(Lead::Lucia);
    lab.now += Duration::from_millis(300);
    lab.step(true);
    assert!(!lab.deck.snapshot().backing_up());
    while snapshots() < 3 && Instant::now() < lab.now + Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(snapshots(), 3);
    lab.step(true);
    lab.step(true);
    assert_eq!(lab.bytes, start);
    assert!(lab.g.live.get() == [80, 90, 60, 60]);
    println!(
        "PASS verified separate snapshots on apply and undo; role change canceled queued edit; no game execution"
    );
}

#[test]
fn dense_guest_maps_yield_and_resume_without_discarding_later_entries() {
    let (mut b, r) = storage(64 * 1024);
    b.fill(0);
    for n in 0..310 {
        b[n * 4] = MAP_TYPE;
    }
    actor_map(&mut b, 32 * 1024, Lead::Jason);
    let mut db = roster::Roster::default();
    let start = Instant::now();
    assert!(db.read(r, Lead::Jason, start, true).is_none());
    assert!(db.discovery().is_some());
    assert!(
        db.read(r, Lead::Jason, start + Duration::from_millis(30), true)
            .is_none()
    );
    assert_eq!(
        db.read(r, Lead::Jason, start + Duration::from_millis(60), true)
            .unwrap()
            .level,
        [2, 3, 1]
    );
    assert!(db.discovery().is_none());
}

#[test]
fn withdrawing_a_confirmation_or_moving_a_level_before_apply_never_overwrites_progress() {
    let mut lab = Lab::new();
    lab.press(TrainMax);
    lab.deck.disarm();
    lab.press(TrainMax);
    assert_eq!(lab.data().level, [2, 3, 1]);
    set_word(&mut lab.bytes, DATA + 24, 49);
    lab.press(TrainMax);
    assert_eq!(get_word(&lab.bytes, DATA + 24), 49);
    assert_eq!(lab.data().level, [2, 3, 1]);
    assert!(lab.g.writes.borrow().is_empty());
}

#[test]
fn leaving_and_reopening_in_one_tick_cancels_the_confirmed_edit_but_not_an_active_floor() {
    let mut lab = Lab::new();
    lab.confirm(TrainHold);
    let before = lab.bytes.clone();
    lab.deck.apply(TrainPower, 4);
    lab.press(TrainApply);
    lab.deck.trigger_at(TrainApply, lab.now);
    lab.deck.show_story(false);
    lab.deck.show_story(true);
    lab.step(true);
    assert_eq!(lab.deck.current(TrainPower), 0);
    assert!(lab.locked());
    assert!(lab.g.writes.borrow().is_empty());
    assert_eq!(lab.bytes, before);
}

#[test]
fn undo_preserves_prior_secondary_stats_and_rejects_later_stat_drift() {
    let mut lab = Lab::new();
    // The secondary CurrentLevel stat can lag a completed phone workout.
    let orig = [0, 3, 0];
    lab.g.levels.set(orig);
    let before = lab.bytes.clone();
    lab.confirm(TrainMax);
    assert_eq!(lab.g.levels.get(), [3; 3]);
    lab.confirm(TrainUndo);
    assert_eq!(lab.g.levels.get(), orig);
    assert_eq!(lab.bytes, before);
    lab.confirm(TrainMax);
    let after = lab.bytes.clone();
    lab.g.levels.set([3, 0, 3]);
    let count = lab.g.writes.borrow().len();
    lab.confirm(TrainUndo);
    assert_eq!(lab.g.levels.get(), [3, 0, 3]);
    assert_eq!(lab.g.writes.borrow().len(), count);
    assert_eq!(lab.bytes, after);
    assert_eq!(
        lab.deck.snapshot().row(TrainUndo, None).0,
        Reply::RankConflict.text()
    );
}

#[test]
fn special_strength_is_read_only_even_when_selecting_a_lower_level() {
    let mut lab = Lab::new();
    lab.g.lead.set(Lead::Lucia);
    set_word(&mut lab.bytes, 2048 + DATA + 20, 4);
    set_word(&mut lab.bytes, 2048 + DATA + 4, 16);
    lab.g.levels.set([4, 2, 0]);
    lab.g.saved.set([100, 90, 60, 100]);
    lab.g.live.set(lab.g.saved.get());
    lab.now += Duration::from_secs(1);
    lab.step(true);
    lab.deck.apply(TrainPower, 1);
    assert_eq!(lab.deck.current(TrainPower), 0);
    lab.confirm(TrainMax);
    assert_eq!(lab.data().level, [5, 4, 4]);
    assert_eq!(lab.g.saved.get(), [100, 100, 60, 100]);
    assert_eq!(lab.data().body, 16);
    assert_eq!(lab.data().points[0], 45);
    assert_eq!(lab.g.levels.get(), [4, 3, 3]);
}

#[test]
fn a_saved_or_live_decline_prevents_the_next_automatic_retry() {
    let mut lab = Lab::new();
    lab.confirm(TrainHold);
    assert!(lab.locked());
    set_word(&mut lab.bytes, DATA + 32, 1);
    lab.g.fail_rank.set(Some(1));
    lab.g.levels.set([1, 1, 0]);
    lab.g.saved.set([80, 80, 60, 60]);
    lab.g.live.set(lab.g.saved.get());
    lab.now += Duration::from_secs(1);
    lab.step(false);
    assert!(!lab.locked());
    let writes = lab.g.writes.borrow().len();
    assert!(writes > 0);
    for _ in 0..120 {
        lab.step(false);
    }
    assert_eq!(writes, lab.g.writes.borrow().len());
    assert_eq!(get_word(&lab.bytes, DATA + 32), 1);
    assert_eq!(lab.g.levels.get(), [1, 1, 0]);
}

#[cfg(feature = "diagnostics")]
#[test]
#[ignore = "local 64 MiB story VM fixture; run explicitly, no title execution"]
fn training_discovery_budget() {
    let mut bytes = vec![0u64; (64 << 20) / 8];
    actor_map(&mut bytes, (64 << 20) - 4096, Lead::Lucia);
    let r = Region::fixture(&mut bytes, MAP_TYPE as usize);
    let mut db = roster::Roster::default();
    let now = Instant::now();
    let mut busy = Vec::new();
    for i in 0..128 {
        let start = Instant::now();
        let p = db.read(r, Lead::Lucia, now + Duration::from_millis(i * 20), true);
        busy.push(start.elapsed().as_micros());
        assert_eq!(p.is_some(), i == 127);
    }
    busy.sort_unstable();
    let start = Instant::now();
    for _ in 0..200 {
        assert!(db.read(r, Lead::Lucia, now, false).is_some());
    }
    let average = start.elapsed().as_micros() / 200;
    println!(
        "PASS 64 MiB mock region, 128 bounded ticks, us/tick p50={} p95={} max={}, cached poll mean={} us",
        busy[64], busy[121], busy[127], average
    );
    assert_eq!(bytes.last(), Some(&0));
}
