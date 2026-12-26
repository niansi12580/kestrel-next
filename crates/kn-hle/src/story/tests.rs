//! Deterministic script-fiber fixtures. These never start the title or load a DLL.
use std::cell::{Cell, RefCell};
use std::time::Duration;

use super::*;
use aim::{Delta, Feed, Tracker};
use bridge::{Mode, Support};
use catalog::{GROUPS, Options, Tool::*};
use engine::Engine;
use native::{Args, Calls, Entity, Game, Op, Point};

const PLAYER: Entity = Entity(0x1_0000_0001, 0x2_0000_0002);
const CAR: Entity = Entity(3, 4);
const NPC: Entity = Entity(5, 6);
const SECOND: Entity = Entity(7, 8);

fn packed(p: Point) -> [u64; 2] {
    [
        u64::from(p.x.to_bits()) | (u64::from(p.y.to_bits()) << 32),
        u64::from(p.z.to_bits()),
    ]
}

struct Fixture {
    history: RefCell<Vec<(Op, Vec<u64>)>>,
    player: Cell<Entity>,
    car: Cell<Entity>,
    phone: Cell<bool>,
    vehicle_hp: Cell<[f32; 3]>,
    burst: Cell<u8>,
    ignore_repair: Cell<bool>,
    pos: Cell<Point>,
    rotation: Cell<Point>,
    other: Cell<Point>,
    health: Cell<i32>,
    wanted: Cell<i32>,
    cap: Cell<i32>,
    offline: Cell<bool>,
    foes: RefCell<Vec<(Entity, Point)>>,
    bad: Cell<Option<Op>>,
    cash_calls: Cell<u32>,
    given: Cell<Option<u32>>,
    spawned: Cell<Option<u64>>,
    ground: Cell<Option<f32>>,
    waypoint: Cell<Point>,
    scans: Cell<u32>,
    // Emulate the visible post effect separately from the index reported
    // on the script fiber. A drawn preset need not have a synchronous id.
    night_index: Cell<i32>,
    night_visible: Cell<bool>,
    delay_filter_index: Cell<bool>,
    refuse_clears: Cell<u8>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            history: RefCell::default(),
            player: Cell::new(PLAYER),
            car: Cell::default(),
            phone: Cell::default(),
            vehicle_hp: Cell::new([1000.0; 3]),
            burst: Cell::default(),
            ignore_repair: Cell::default(),
            pos: Cell::new(Point::new(10.0, 11.0, 12.0)),
            other: Cell::new(Point::new(17.0, 15.0, 15.0)),
            rotation: Cell::default(),
            health: Cell::new(80),
            wanted: Cell::new(2),
            cap: Cell::new(4),
            offline: Cell::new(true),
            foes: RefCell::new(vec![(NPC, Point::new(1.0, 20.0, 0.3))]),
            bad: Cell::new(None),
            cash_calls: Cell::default(),
            given: Cell::default(),
            spawned: Cell::default(),
            ground: Cell::new(Some(10.0)),
            waypoint: Cell::new(Point::new(20.0, 30.0, 0.0)),
            scans: Cell::default(),
            night_index: Cell::new(-1),
            night_visible: Cell::default(),
            delay_filter_index: Cell::default(),
            refuse_clears: Cell::default(),
        }
    }
}

impl Fixture {
    fn count(&self, op: Op) -> usize {
        self.history
            .borrow()
            .iter()
            .filter(|(id, _)| *id == op)
            .count()
    }
    fn last(&self, op: Op) -> Vec<u64> {
        self.history
            .borrow()
            .iter()
            .rev()
            .find(|(id, _)| *id == op)
            .unwrap_or_else(|| panic!("expected {op:?}"))
            .1
            .clone()
    }
}

impl Game for Fixture {
    fn invoke(&self, op: Op, a: &Args) -> [u64; 2] {
        use Op::*;
        let a = a.cells();
        self.history.borrow_mut().push((op, a.to_vec()));
        let entity = if a.len() >= 2 {
            Entity(a[0], a[1])
        } else {
            Entity::default()
        };
        let value = match op {
            PlayerPedId => return [self.player.get().0, self.player.get().1],
            GetVehiclePedIsUsing => return [self.car.get().0, self.car.get().1],
            DoesEntityExist => u64::from(entity.valid()),
            IsPedRunningMobilePhoneTask => {
                assert_eq!(entity, self.player.get());
                assert_eq!(a.len(), 3);
                assert!(a[2] <= 1);
                u64::from(self.phone.get())
            }
            GetVehicleBodyHealth | GetVehicleEngineHealth | GetVehiclePetrolTankHealth => {
                assert_eq!(entity, self.car.get());
                let index = match op {
                    GetVehicleBodyHealth => 0,
                    GetVehicleEngineHealth => 1,
                    _ => 2,
                };
                u64::from(self.vehicle_hp.get()[index].to_bits())
            }
            IsVehicleTyreBurst => {
                assert_eq!(entity, self.car.get());
                assert_eq!(a.len(), 4);
                assert!(a[2] < 8 && a[3] == 0);
                u64::from(self.burst.get() & (1 << a[2]) != 0)
            }
            SetVehicleFixed if !self.ignore_repair.get() => {
                self.vehicle_hp.set([1000.0; 3]);
                self.burst.set(0);
                0
            }
            GetEntityHealth => self.health.get() as u64,
            GetEntityMaxHealth => 200,
            SetEntityHealth => {
                self.health.set(a[2] as i32);
                0
            }
            ViGetPedVitalMax => 100f32.to_bits() as u64,
            GetMaxWantedLevel => self.cap.get() as u64,
            SetMaxWantedLevel => {
                self.cap.set(a[0] as i32);
                0
            }
            ClearPlayerWantedLevel => {
                self.wanted.set(0);
                0
            }
            GetPlayerWantedLevel => self.wanted.get() as u64,
            ViRaisePlayerWantedLevel => {
                self.wanted.set(a[2] as i32);
                0
            }
            IsPlayerOnline => u64::from(!self.offline.get()),
            IsEntityOnScreen
            | IsPedInCombat
            | IsPedHuman
            | IsEntityVisible
            | IsPedOnFoot
            | IsAimCamActive
            | HasEntityClearLosToEntity
            | IsGameplayCamRendering
            | IsScreenFadedIn
            | IsWaypointActive
            | HasCollisionLoadedAroundEntity
            | GetVehicleTyresCanBurst => 1,
            GetEntityCanBeDamaged => u64::from(self.protection(entity).1),
            GetGameplayCamFov => 60.0f32.to_bits() as u64,
            GetGameplayCamRot => return packed(self.rotation.get()),
            GetEntityCoords => {
                let point = self
                    .foes
                    .borrow()
                    .iter()
                    .find(|(e, _)| *e == entity)
                    .map_or(self.pos.get(), |(_, p)| *p);
                return packed(point);
            }
            GetWaypointCoords => return packed(self.waypoint.get()),
            GetOffsetFromEntityInWorldCoords => return packed(self.other.get()),
            GetEntityForwardVector => return packed(Point::new(0.0, 1.0, 0.0)),
            SetEntityCoords => {
                self.pos.set(Point::new(
                    f32::from_bits(a[2] as u32),
                    f32::from_bits((a[2] >> 32) as u32),
                    f32::from_bits(a[3] as u32),
                ));
                0
            }
            GetTimecycleModifierIndex => self.night_index.get() as u32 as u64,
            SetTransitionTimecycleModifier => {
                self.night_visible.set(true);
                if !self.delay_filter_index.get() {
                    self.night_index.set(34);
                }
                0
            }
            ClearTimecycleModifier => {
                let left = self.refuse_clears.get();
                if left == 0 {
                    self.night_index.set(-1);
                    self.night_visible.set(false);
                } else {
                    self.refuse_clears.set(left - 1);
                }
                0
            }
            _ => 0,
        };
        [
            if self.bad.get() == Some(op) {
                u64::from(value == 0)
            } else {
                value
            },
            0,
        ]
    }
    fn peds(&self, dst: &mut [Entity]) -> usize {
        self.scans.set(self.scans.get() + 1);
        let foes = self.foes.borrow();
        for (out, (e, _)) in dst.iter_mut().zip(foes.iter()) {
            *out = *e;
        }
        foes.len()
    }
    fn spawn(&self, key: u64, _: Point, _: f32) -> bool {
        self.spawned.set(Some(key));
        true
    }
    fn give(&self, player: Entity, key: u32) -> bool {
        assert_eq!(player, self.player.get());
        self.given.set(Some(key));
        true
    }
    fn cash(&self) -> bool {
        self.cash_calls.set(self.cash_calls.get() + 1);
        true
    }
    fn ground(&self, _: Point) -> Option<f32> {
        self.ground.get()
    }
}

struct Lab {
    g: Fixture,
    b: Arc<Bridge>,
    deck: Deck,
    engine: Engine,
    now: Instant,
}

impl Lab {
    fn ready() -> Self {
        let b = Arc::new(Bridge::default());
        let mut lab = Self {
            g: Fixture::default(),
            deck: Deck::fixture(b.clone()),
            b,
            engine: Engine::default(),
            now: Instant::now(),
        };
        lab.tick();
        lab
    }
    fn tick(&mut self) {
        self.now += Duration::from_millis(16);
        self.engine
            .tick(&self.g, &self.b, Support::default(), true, true, self.now);
    }
    fn run(&mut self, tool: Tool) {
        self.deck.trigger_at(tool, self.now);
        self.tick();
    }
}

#[test]
fn public_sdk_cells_preserve_sign_bits_float_and_two_cell_arguments() {
    let g = Fixture::default();
    let point = Point::new(-42.125, 2.0, 8.25);
    g.set_entity_coords(PLAYER, point, false, true, false, true, -1.0);
    let [xy, z] = packed(point);
    assert_eq!(
        g.last(Op::SetEntityCoords),
        [PLAYER.0, PLAYER.1, xy, z, 0, 1, 0, 1, 0xbf800000]
    );
    assert_eq!(g.get_entity_coords(PLAYER, false), point);
    g.set_gravity_level(-1);
    assert_eq!(g.last(Op::SetGravityLevel), [0xffff_ffff]);
    assert_eq!(Op::GetEntityCoords.results(), 2);
    assert_eq!(Op::GetEntityHealth.results(), 1);
    assert_eq!(Op::SetEntityCoords.results(), 0);
    assert!(Op::ALL.iter().all(|op| op.results() <= 2));
}

#[test]
fn every_option_is_reachable_with_no_default_effects_and_bounded_choices() {
    let mut o = Options::default();
    assert_eq!(o.active(), 0);
    assert!(Tool::ALL.len() <= 128);
    for &t in Tool::ALL {
        assert!(
            matches!(t, Group | Reset) || GROUPS.iter().any(|(_, group)| group.contains(&t)),
            "{t:?}"
        );
        assert!(!t.label().is_empty() && !t.about().is_empty());
        assert_eq!(o.count(t) == 0, t.action(), "{t:?}");
        assert!(!o.set(t, usize::MAX));
        for i in 0..o.count(t) {
            o.set(t, i);
            assert!(!o.value(t, i).is_empty());
        }
    }
    assert!(GROUPS.iter().all(|(_, group)| group.len() <= 11));
    for shelf in inventory::WEAPONS {
        assert!(shelf.items.iter().all(|(_, key)| *key != 0));
    }
    for shelf in inventory::MODELS {
        assert!(shelf.items.iter().all(|(_, key)| *key != 0));
    }
    o.reset(false);
    assert_eq!(o.active(), 0);
    assert_eq!(o.at(Group), GROUPS.len() - 1);
}

#[test]
fn aim_gain_is_additive_monotonic_and_has_no_scans_at_stock() {
    let g = Fixture::default();
    let mut o = Options::default();
    let now = Instant::now();
    let mut last = 0.0;
    for i in 0..o.count(Strength) {
        o.set(Strength, i);
        let step = Tracker::default().track(&g, PLAYER, o, 1, now);
        if i == 0 {
            assert_eq!(step, None);
            assert_eq!(g.scans.get(), 0);
            continue;
        }
        let d = step.unwrap();
        assert!(d.yaw < 0.0 && d.pitch > 0.0);
        assert!(-d.yaw > last && -d.yaw <= 1.5_f32.to_radians());
        last = -d.yaw;
        println!(
            "extra {}%: yaw={:.4} deg pitch={:.4} deg",
            catalog::GAIN[i],
            d.yaw.to_degrees(),
            d.pitch.to_degrees()
        );
    }
}

#[test]
fn aim_rechecks_combat_visibility_life_and_foot_state_each_tick() {
    let mut o = Options::default();
    o.set(Strength, 12);
    for op in [
        Op::IsPedAPlayer,
        Op::IsPedInCombat,
        Op::IsEntityOnScreen,
        Op::IsPedHuman,
        Op::IsEntityDead,
        Op::IsEntityVisible,
        Op::HasEntityClearLosToEntity,
        Op::IsAimCamActive,
        Op::IsGameplayCamRendering,
        Op::IsCinematicCamRendering,
        Op::IsPedOnFoot,
        Op::DoesEntityExist,
    ] {
        let now = Instant::now();
        let mut tracker = Tracker::default();
        let g = Fixture::default();
        assert!(tracker.track(&g, PLAYER, o, 0, now).is_some());
        g.bad.set(Some(op));
        assert!(
            tracker
                .track(&g, PLAYER, o, 0, now + Duration::from_millis(16))
                .is_none(),
            "{op:?}"
        );
    }
}

#[test]
fn aim_radius_range_wrap_and_target_preference() {
    let mut o = Options::default();
    o.set(Strength, 4);
    let g = Fixture::default();
    for (e, point) in [
        (PLAYER, Point::new(1.0, 20.0, 0.3)),
        (NPC, Point::new(10.0, 20.0, 0.0)),
        (NPC, Point::new(1.0, 80.0, 0.0)),
        (NPC, Point::new(0.0, -20.0, 0.0)),
        (NPC, Point::new(0.1, 0.0, 0.0)),
        (NPC, Point::new(f32::NAN, 20.0, 0.0)),
    ] {
        *g.foes.borrow_mut() = vec![(e, point)];
        assert!(
            Tracker::default()
                .track(&g, PLAYER, o, 0, Instant::now())
                .is_none()
        );
    }
    g.rotation.set(Point::new(0.0, 0.0, 179.0));
    *g.foes.borrow_mut() = vec![(NPC, Point::new(0.25, -20.0, 0.0))];
    assert!(
        Tracker::default()
            .track(&g, PLAYER, o, 0, Instant::now())
            .unwrap()
            .yaw
            > 0.0
    );

    for keep in [true, false] {
        let g = Fixture::default();
        o.set(Lock, usize::from(!keep));
        let mut tracker = Tracker::default();
        let now = Instant::now();
        assert!(tracker.track(&g, PLAYER, o, 0, now).unwrap().yaw < 0.0);
        g.foes
            .borrow_mut()
            .push((SECOND, Point::new(-0.4, 20.0, 0.0)));
        for i in 1..=10 {
            let d = tracker
                .track(&g, PLAYER, o, 0, now + Duration::from_millis(i * 16))
                .unwrap();
            if i == 10 {
                assert_eq!(d.yaw < 0.0, keep);
            }
        }
    }
}

#[test]
fn scan_is_bounded_and_invalid_handles_never_reach_combat_calls() {
    let g = Fixture::default();
    *g.foes.borrow_mut() = vec![(NPC, Point::new(1.0, -8.0, 0.0)); 999];
    let mut o = Options::default();
    o.set(Strength, 12);
    let mut tr = Tracker::default();
    assert!(tr.track(&g, PLAYER, o, 0, Instant::now()).is_none());
    assert!(g.count(Op::GetEntityCoords) <= 24);
    assert_eq!(g.count(Op::IsPedInCombat), 0);
    assert_eq!(g.scans.get(), 1);
}

#[test]
fn short_aim_holds_cover_the_pool_without_keeping_a_stale_target() {
    let g = Fixture::default();
    let mut o = Options::default();
    o.set(Strength, 8);
    let mut tr = Tracker::default();
    let now = Instant::now();
    let behind = (SECOND, Point::new(1.0, -8.0, 0.0));
    let ahead = (NPC, Point::new(1.0, 20.0, 0.3));
    *g.foes.borrow_mut() = vec![behind; 246];
    g.foes.borrow_mut().push(ahead);
    for epoch in 0..11 {
        let t = now + Duration::from_millis(epoch * 200);
        let before = g.count(Op::GetEntityCoords);
        assert_eq!(tr.track(&g, PLAYER, o, epoch, t).is_some(), epoch == 10);
        assert!(g.count(Op::GetEntityCoords) - before <= 24);
        tr.clear();
        tr.clear(); // repeated idle ticks must not restart the scan
    }
    assert_eq!(tr.checks.on_screen, 11 * 24);
    assert_eq!(tr.checks.in_cone, 1);
    assert_eq!(tr.checks.clear_los, 1);
    g.foes.borrow_mut().clear();
    assert!(
        tr.track(&g, PLAYER, o, 11, now + Duration::from_secs(3))
            .is_none()
    );
    g.foes.borrow_mut().push(ahead);
    assert!(
        tr.track(&g, PLAYER, o, 12, now + Duration::from_secs(4))
            .is_some()
    );
    assert_eq!(tr.acquired, 2);
}

#[test]
fn aim_counters_separate_passers_by_from_obstructed_targets() {
    let g = Fixture::default();
    let mut o = Options::default();
    o.set(Strength, 8);
    let mut tr = Tracker::default();
    for (epoch, op) in [Op::IsPedInCombat, Op::HasEntityClearLosToEntity]
        .into_iter()
        .enumerate()
    {
        g.bad.set(Some(op));
        assert!(
            tr.track(&g, PLAYER, o, epoch as u64, Instant::now())
                .is_none()
        );
    }
    assert_eq!(tr.checks.visible_npc, 2);
    assert_eq!(tr.checks.in_combat, 1);
    assert_eq!(tr.checks.clear_los, 0);
    assert_eq!(tr.acquired, 0);
}

#[test]
fn release_focus_timeout_and_camera_blends_cannot_replay_a_turn() {
    let f = Feed::default();
    let mut o = Options::default();
    o.set(Strength, 4);
    f.configure(o);
    let now = Instant::now();
    let d = Some(Delta {
        yaw: -0.01,
        pitch: 0.002,
    });
    f.poll(now, true, false);
    let epoch = f.epoch(now).unwrap();
    f.send(now, epoch, d);
    assert_eq!(f.take(now, 1, true, false), d);
    assert_eq!(f.take(now + Duration::from_micros(200), 2, true, false), d);
    assert_eq!(
        f.take(now + Duration::from_micros(300), 1, true, false),
        None
    );
    f.send(now, epoch, d);
    assert_eq!(
        f.take(now + Duration::from_millis(50), 1, true, false),
        None
    );
    f.poll(now, false, false);
    f.poll(now, true, false);
    f.send(now, epoch, d);
    assert_eq!(f.take(now, 1, true, false), None, "old physical hold");
    let fresh = f.epoch(now).unwrap();
    f.send(now, fresh, d);
    assert_eq!(
        f.take(now, 1, false, false),
        None,
        "released before input poll"
    );
    assert_eq!(f.epoch(now), None);
    f.poll(now, false, true);
    f.send(now, f.epoch(now).unwrap(), d);
    assert_eq!(f.take(now, 1, false, true), None, "manual override");
    f.poll(now, false, true);
    f.send(now, f.epoch(now).unwrap(), d);
    assert_eq!(f.take(now, 1, false, false), d);
    f.cancel();
    assert_eq!(f.take(now, 2, false, false), None);
    o.set(Input, 1);
    f.configure(o);
    f.poll(now, false, true);
    assert_eq!(f.epoch(now), None);
    o.set(Input, 2);
    f.configure(o);
    f.poll(now, true, false);
    assert_eq!(f.epoch(now), None);
    o.set(Strength, 0);
    f.configure(o);
    assert!(!f.active());
}

#[test]
fn end_to_end_story_poll_script_camera_and_reset() {
    let mut lab = Lab::ready();
    lab.deck.apply(Strength, 8);
    let now = lab.now + Duration::from_millis(16);
    lab.b.feed.poll(now, true, false);
    lab.engine
        .tick(&lab.g, &lab.b, Support::default(), true, false, now);
    assert!(lab.b.feed.take(now, 1, true, false).unwrap().yaw < 0.0);
    lab.b.feed.poll(now, true, false);
    lab.engine
        .tick(&lab.g, &lab.b, Support::default(), true, true, now);
    assert!(lab.b.feed.take(now, 1, true, false).is_none());
    lab.deck.apply(God, 1);
    lab.deck.apply(Cone, 0);
    lab.run(AimReset);
    assert!(!lab.b.feed.active());
    assert_eq!(lab.deck.current(Strength), 0);
    assert_eq!(lab.deck.current(Cone), Options::default().at(Cone));
    assert_eq!(lab.deck.current(God), 1);
}

// Model the two independent flags, rather than assuming a damage query is
// the inverse of invincibility. The title can briefly report no damage for
// other reasons, even before this menu has ever touched the character.
impl Fixture {
    fn protection(&self, entity: Entity) -> (bool, bool) {
        let mut flags = (false, true);
        for (op, args) in self.history.borrow().iter() {
            if !args.starts_with(&[entity.0, entity.1]) {
                continue;
            }
            match op {
                Op::SetEntityInvincible => flags.0 = args[2] != 0,
                Op::SetEntityCanBeDamaged => flags.1 = args[2] != 0,
                _ => {}
            }
        }
        flags
    }

    fn simulated_hit(&self) {
        if self.protection(self.player.get()) == (false, true) {
            self.health.set(self.health.get() - 10);
        }
    }
}

#[test]
fn god_off_allows_damage_even_after_a_temporary_no_damage_read() {
    for hold_ms in [678, 538] {
        for prior_block in [true, false] {
            let mut lab = Lab::ready();
            // The second toggle happened with a different tool still active.
            if hold_ms == 538 {
                lab.deck.apply(Strength, 12);
            }
            if prior_block {
                lab.g.bad.set(Some(Op::GetEntityCanBeDamaged));
            }
            lab.deck.apply(God, 1);
            lab.tick();
            lab.g.bad.set(None);
            lab.g.simulated_hit();
            assert_eq!(lab.g.health.get(), 80);
            assert_eq!(lab.g.protection(PLAYER), (true, false));
            // Cross the periodic reapply, then close F10 on the off edge.
            lab.now += Duration::from_millis(400);
            lab.tick();
            lab.deck.apply(God, 0);
            lab.now += Duration::from_millis(hold_ms - 416);
            lab.engine
                .tick(&lab.g, &lab.b, Support::default(), true, false, lab.now);
            lab.g.simulated_hit();
            println!(
                "hold={hold_ms}ms prior_block={prior_block} after={:?} simulated_hp={}",
                lab.g.protection(PLAYER),
                lab.g.health.get()
            );
            assert_eq!(lab.g.protection(PLAYER), (false, true));
            assert_eq!(lab.g.health.get(), 70);
            let writes = lab.g.count(Op::SetEntityInvincible);
            for _ in 0..80 {
                lab.tick();
            }
            assert_eq!(lab.g.count(Op::SetEntityInvincible), writes);
            assert_eq!(lab.g.health.get(), 70);
        }
    }
}

#[test]
fn god_off_releases_only_owned_flags_on_reset_pause_and_switch() {
    for mode in 0..4 {
        let mut lab = Lab::ready();
        lab.g.car.set(CAR);
        lab.g.bad.set(Some(Op::GetEntityCanBeDamaged));
        lab.deck.apply(God, 1);
        lab.deck.apply(CarGod, 1);
        lab.tick();
        lab.g.bad.set(None);
        match mode {
            0 => lab.run(Reset),
            1 => lab
                .engine
                .tick(&lab.g, &lab.b, Support::default(), false, true, lab.now),
            2 => {
                lab.g.player.set(SECOND);
                lab.g.car.set(Entity::default());
                lab.tick();
                assert_eq!(lab.g.protection(SECOND), (true, false));
                lab.run(Reset);
                assert_eq!(lab.g.protection(SECOND), (false, true));
            }
            _ => {
                lab.deck.apply(God, 0);
                lab.tick();
                assert_eq!(lab.g.protection(PLAYER), (false, true));
                assert_eq!(lab.g.protection(CAR), (true, false));
                lab.deck.apply(CarGod, 0);
                lab.tick();
            }
        }
        assert_eq!(lab.g.protection(PLAYER), (false, true), "mode {mode}");
        assert_eq!(lab.g.protection(CAR), (false, true), "mode {mode}");
        assert_eq!(lab.g.last(Op::SetVehicleTyresCanBurst), [CAR.0, CAR.1, 1]);
    }
}

#[test]
fn god_off_does_not_touch_unprotected_actors_or_force_damage_every_frame() {
    let mut lab = Lab::ready();
    lab.g.car.set(CAR);
    lab.deck.apply(God, 1);
    lab.deck.apply(God, 0); // both changes arrived before the script tick
    lab.tick();
    lab.run(Reset);
    lab.deck.apply(Strength, 4);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetEntityInvincible), 0);
    assert_eq!(lab.g.count(Op::SetEntityCanBeDamaged), 0);
    lab.deck.apply(God, 1);
    lab.tick();
    lab.deck.apply(God, 0);
    lab.tick();
    assert_eq!(lab.g.last(Op::SetEntityInvincible), [PLAYER.0, PLAYER.1, 0]);
    assert_eq!(
        lab.g.last(Op::SetEntityCanBeDamaged),
        [PLAYER.0, PLAYER.1, 1]
    );
    assert_eq!(lab.g.count(Op::SetVehicleCanBeVisiblyDamaged), 0);
    // A subsequent protection set by a mission must be left alone.
    lab.g.set_entity_can_be_damaged(PLAYER, false);
    lab.run(Reset);
    lab.deck.apply(Strength, 1);
    for _ in 0..90 {
        lab.tick();
    }
    assert_eq!(lab.g.protection(PLAYER), (false, false));
}

#[test]
fn automatic_repair_leaves_the_phone_and_pristine_cars_alone() {
    for god in [true, false] {
        let mut lab = Lab::ready();
        lab.g.car.set(CAR);
        lab.deck.apply(CarGod, usize::from(god));
        lab.deck.apply(AutoFix, 1);
        for _ in 0..350 {
            lab.tick();
        }
        assert_eq!(lab.g.count(Op::SetVehicleFixed), 0);
        assert_eq!(lab.g.count(Op::SetVehicleTyreFixed), 0);
        assert_eq!(lab.g.count(Op::SetVehicleDirtLevel), 0);
        let reads = lab.g.count(Op::GetVehicleBodyHealth);
        assert!((13..=15).contains(&reads), "poll rate changed: {reads}");
        lab.g.phone.set(true);
        lab.g.vehicle_hp.set([600.0, 900.0, 1000.0]);
        lab.g.burst.set(1 << 5);
        // Hold past the keyboard's 8 s put-away heuristic. No repairs,
        // including when an unrelated toggle requests a forced refresh.
        for i in 0..1000 {
            if i == 500 {
                lab.deck.apply(Ammo, 1);
            }
            lab.tick();
        }
        assert_eq!(lab.g.count(Op::GetVehicleBodyHealth), reads);
        assert_eq!(lab.g.count(Op::SetVehicleFixed), 0);
        assert_eq!(lab.g.count(Op::SetVehicleTyreFixed), 0);
        assert_eq!(lab.g.protection(CAR), (god, !god));
        lab.g.phone.set(false);
        for _ in 0..300 {
            lab.tick();
        }
        assert_eq!(lab.g.count(Op::SetVehicleFixed), 1);
        assert_eq!(lab.g.count(Op::SetVehicleTyreFixed), 8);
        assert_eq!(lab.g.vehicle_hp.get(), [1000.0; 3]);
        assert_eq!(lab.g.burst.get(), 0);
        assert_eq!(lab.g.last(Op::SetVehicleFixed), [CAR.0, CAR.1]);
        assert_eq!(lab.g.protection(CAR), (god, !god));
    }
}

#[test]
fn automatic_repair_rearms_for_each_component_and_new_flat() {
    let mut lab = Lab::ready();
    lab.g.car.set(CAR);
    lab.deck.apply(AutoFix, 1);
    lab.tick();
    for i in 0..3 {
        let mut hp = [1000.0; 3];
        hp[i] = 912.0;
        lab.g.vehicle_hp.set(hp);
        lab.now += Duration::from_millis(400);
        lab.tick();
        assert_eq!(lab.g.count(Op::SetVehicleFixed), i + 1);
    }
    for tyre in 0..8 {
        lab.g.burst.set(1 << tyre);
        lab.now += Duration::from_millis(400);
        lab.tick();
        assert_eq!(lab.g.count(Op::SetVehicleFixed), 4 + tyre);
    }
    lab.deck.apply(AutoFix, 0);
    lab.g.vehicle_hp.set([740.0; 3]);
    let calls = lab.g.count(Op::IsPedRunningMobilePhoneTask);
    for _ in 0..120 {
        lab.tick();
    }
    assert_eq!(lab.g.count(Op::IsPedRunningMobilePhoneTask), calls);
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 11);
    lab.run(Fix);
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 12);
}

#[test]
fn automatic_repair_never_replays_stale_phone_work() {
    let mut lab = Lab::ready();
    lab.g.car.set(CAR);
    lab.g.phone.set(true);
    lab.g.vehicle_hp.set([200.0; 3]);
    lab.deck.apply(AutoFix, 1);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 0);
    lab.g.car.set(Entity::default());
    lab.g.phone.set(false);
    for _ in 0..40 {
        lab.tick();
    }
    assert_eq!(lab.g.count(Op::IsPedRunningMobilePhoneTask), 1);
    lab.g.car.set(SECOND);
    lab.g.vehicle_hp.set([1000.0; 3]);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 0);
    lab.g.vehicle_hp.set([990.0; 3]);
    lab.g.phone.set(true);
    lab.now += Duration::from_secs(1);
    lab.tick();
    lab.run(Fix); // a one-shot manual request still works
    lab.g.phone.set(false);
    for _ in 0..120 {
        lab.tick();
    }
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 1);
    assert_eq!(lab.g.last(Op::SetVehicleFixed), [SECOND.0, SECOND.1]);
}

#[test]
fn automatic_repair_does_not_loop_on_unknown_or_stuck_readings() {
    let mut lab = Lab::ready();
    lab.g.car.set(CAR);
    lab.g.ignore_repair.set(true);
    lab.deck.apply(AutoFix, 1);
    for missing in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        lab.g.vehicle_hp.set([450.0, missing, 980.0]);
        lab.now += Duration::from_secs(1);
        lab.tick();
    }
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 0);
    lab.g.vehicle_hp.set([450.0, 0.0, 1000.0]);
    lab.g.burst.set(4);
    for _ in 0..500 {
        lab.tick();
    }
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 1);
    lab.g.vehicle_hp.set([449.9, 0.0, 1000.0]);
    lab.now += Duration::from_secs(1);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 1);
    lab.g.vehicle_hp.set([440.0, 0.0, 1000.0]);
    lab.now += Duration::from_secs(1);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 2);
    lab.g.car.set(SECOND);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 3);
    assert_eq!(lab.g.last(Op::SetVehicleFixed), [SECOND.0, SECOND.1]);
    lab.deck.apply(AutoFix, 0);
    lab.tick();
    lab.deck.apply(AutoFix, 1);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 4);
}

#[test]
fn automatic_repair_missing_readers_do_not_disable_manual_tools() {
    for reader in [
        Op::IsPedRunningMobilePhoneTask,
        Op::GetVehicleBodyHealth,
        Op::GetVehicleEngineHealth,
        Op::GetVehiclePetrolTankHealth,
        Op::IsVehicleTyreBurst,
    ] {
        let mut support = Support::default();
        assert!(engine::without(&mut support, reader));
        assert!(!support.has(AutoFix));
        for &tool in Tool::ALL {
            if tool != AutoFix {
                assert!(support.has(tool));
            }
        }
    }
}

#[test]
fn actor_vehicle_and_world_restore_only_on_release_or_identity_change() {
    let mut lab = Lab::ready();
    lab.g.car.set(CAR);
    lab.g.vehicle_hp.set([720.0, 980.0, 1000.0]);
    for t in [
        God, Ghost, Stable, Ammo, Focus, Stamina, Never, Police, Everyone, NoCops, CarGod, AutoFix,
        CarGhost, Belt, Freeze, Night, Flee, Traffic, Peds, Gravity, Torque, Weather, Slow,
    ] {
        lab.deck.apply(t, 1);
    }
    lab.tick();
    assert_eq!(lab.g.cap.get(), 0);
    assert_eq!(lab.g.wanted.get(), 0);
    assert_eq!(lab.g.count(Op::SetVehicleTyreFixed), 8);
    assert_eq!(lab.g.count(Op::SetTransitionTimecycleModifier), 1);
    assert_eq!(
        lab.g.last(Op::SetPedInfiniteAmmoClip),
        [PLAYER.0, PLAYER.1, 1]
    );
    assert_eq!(lab.g.last(Op::SetVehicleTyresCanBurst), [CAR.0, CAR.1, 0]);
    lab.g.car.set(Entity::default());
    lab.g.player.set(SECOND);
    lab.tick();
    assert_eq!(lab.g.last(Op::SetVehicleTyresCanBurst), [CAR.0, CAR.1, 1]);
    assert_eq!(
        lab.g.last(Op::SetVehicleCheatPowerIncrease),
        [CAR.0, CAR.1, 1f32.to_bits() as u64]
    );
    assert_eq!(
        lab.g.last(Op::SetPedInfiniteAmmoClip),
        [SECOND.0, SECOND.1, 1]
    );
    assert!(
        lab.g
            .history
            .borrow()
            .iter()
            .any(|(op, a)| *op == Op::SetEntityVisible && a == &[PLAYER.0, PLAYER.1, 1])
    );
    lab.run(Reset);
    assert_eq!(lab.g.cap.get(), 4);
    assert_eq!(lab.g.last(Op::SetGravityLevel), [0]);
    assert_eq!(lab.g.last(Op::PauseClock), [0, 0]);
    assert_eq!(lab.g.last(Op::SetTimeScale), [1f32.to_bits() as u64]);
    assert_eq!(lab.g.last(Op::SetCreateRandomCops), [1]);
    assert_eq!(lab.g.last(Op::SetEntityInvincible), [SECOND.0, SECOND.1, 0]);
    assert_eq!(
        lab.g.last(Op::SetPedInfiniteAmmoClip),
        [SECOND.0, SECOND.1, 0]
    );
    assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
    assert_eq!(lab.g.count(Op::ClearWeatherTypePersist), 1);
    let n = lab.g.count(Op::SetEntityInvincible);
    lab.tick();
    assert_eq!(lab.g.count(Op::SetEntityInvincible), n);
}

#[test]
fn night_off_when_the_index_is_delayed_or_never_published() {
    for delay in [0, 1, 30, 128] {
        let mut lab = Lab::ready();
        lab.g.delay_filter_index.set(true);
        lab.deck.apply(Night, 1);
        lab.tick();
        assert!(lab.g.night_visible.get());
        for _ in 0..delay {
            lab.tick();
        }
        if delay > 0 {
            lab.g.night_index.set(34);
        }
        lab.deck.apply(Night, 0);
        lab.tick();
        assert!(!lab.g.night_visible.get(), "still visible, delay {delay}");
        assert_eq!(lab.g.count(Op::SetTransitionTimecycleModifier), 1);
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
    }
}

#[test]
fn night_four_on_off_cycles_follow_the_log_even_with_other_options_on() {
    let mut lab = Lab::ready();
    lab.g.delay_filter_index.set(true);
    lab.g.car.set(CAR);
    lab.deck.apply(CarGod, 1);
    lab.deck.apply(Regen, 4);
    for (n, hold_ms) in [2437, 1346, 894, 662].into_iter().enumerate() {
        lab.deck.apply(Night, 1);
        lab.tick();
        lab.now += Duration::from_millis(hold_ms);
        lab.tick();
        lab.deck.apply(Night, 0);
        lab.tick();
        assert!(!lab.g.night_visible.get());
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), n + 1);
        assert_eq!(lab.g.count(Op::SetTransitionTimecycleModifier), n + 1);
        assert_eq!(lab.deck.current(CarGod), 1);
        assert_eq!(lab.deck.current(Regen), 4);
    }
}

#[test]
fn night_reset_and_pause_clean_up_even_before_index_arrives() {
    for pause in [false, true] {
        let mut lab = Lab::ready();
        lab.g.delay_filter_index.set(true);
        lab.deck.apply(Night, 1);
        lab.tick();
        if pause {
            lab.now += Duration::from_millis(16);
            lab.engine
                .tick(&lab.g, &lab.b, Support::default(), false, false, lab.now);
        } else {
            lab.run(Reset);
        }
        assert!(!lab.g.night_visible.get());
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
        lab.run(Reset);
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
    }
}

#[test]
fn night_retry_is_bounded_and_never_clears_a_replacement_filter() {
    for changed in [false, true] {
        let mut lab = Lab::ready();
        lab.deck.apply(Night, 1);
        lab.tick();
        lab.g.refuse_clears.set(1);
        lab.deck.apply(Night, 0);
        lab.tick();
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
        if changed {
            lab.g.night_index.set(99);
        }
        for _ in 0..96 {
            lab.tick();
        }
        if changed {
            assert_eq!(lab.g.night_index.get(), 99);
            assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
        } else {
            assert_eq!(lab.g.night_index.get(), -1);
            assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 2);
        }
    }
}

#[test]
fn night_relinquishes_a_preset_replaced_by_a_story_filter() {
    for prior in [false, true] {
        let mut lab = Lab::ready();
        if prior {
            lab.g.night_index.set(17);
        }
        lab.deck.apply(Night, 1);
        lab.tick();
        assert_eq!(
            lab.g.count(Op::SetTransitionTimecycleModifier),
            usize::from(!prior)
        );
        lab.g.night_index.set(17);
        lab.deck.apply(Night, 0);
        lab.tick();
        lab.run(Reset);
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 0);
        assert_eq!(lab.g.night_index.get(), 17);
    }
}

#[test]
fn night_unknown_index_and_visible_tint_release_without_a_second_set() {
    let mut lab = Lab::ready();
    lab.deck.apply(Night, 1);
    lab.tick();
    lab.g.night_index.set(-1);
    lab.g.delay_filter_index.set(true);
    lab.now += Duration::from_millis(550);
    lab.tick();
    lab.run(Reset);
    assert!(!lab.g.night_visible.get());
    assert_eq!(lab.g.count(Op::SetTransitionTimecycleModifier), 1);
    assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
}

#[test]
fn night_sticky_clear_stops_after_two_retries_and_does_not_poll_when_idle() {
    let mut lab = Lab::ready();
    lab.deck.apply(Night, 1);
    lab.tick();
    lab.g.refuse_clears.set(20);
    lab.run(Reset);
    for _ in 0..10 {
        lab.now += Duration::from_millis(16);
        lab.engine
            .tick(&lab.g, &lab.b, Support::default(), true, false, lab.now);
    }
    assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 3);
    let reads = lab.g.count(Op::GetTimecycleModifierIndex);
    for _ in 0..250 {
        lab.tick();
    }
    assert_eq!(lab.g.count(Op::GetTimecycleModifierIndex), reads);
    assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 3);
    lab.g.refuse_clears.set(0);
    lab.run(ClearFilter);
    assert!(lab.g.night_visible.get());
    lab.run(ClearFilter);
    assert!(!lab.g.night_visible.get());
}

#[test]
fn night_manual_clear_is_explicit_can_be_cancelled_and_only_turns_off_night() {
    for ours in [true, false] {
        let mut lab = Lab::ready();
        lab.deck.apply(Regen, 3);
        if !ours {
            lab.g.night_index.set(22);
        }
        lab.deck.apply(Night, 1);
        lab.tick();
        lab.run(ClearFilter);
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 0);
        assert_eq!(lab.deck.current(Night), 1);
        let label = lab.deck.snapshot().status(ClearFilter).0;
        assert!(!label.contains("250,000"));
        lab.deck.disarm();
        lab.run(ClearFilter);
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 0);
        lab.run(ClearFilter);
        for _ in 0..60 {
            lab.tick();
        }
        assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 1);
        assert_eq!(lab.g.night_index.get(), -1);
        assert_eq!(lab.deck.current(Night), 0);
        assert_eq!(lab.deck.current(Regen), 3);
        assert!(!lab.g.night_visible.get());
    }
}

#[test]
fn night_reset_during_pending_confirmation_does_not_clear_ambient_filter() {
    let mut lab = Lab::ready();
    lab.g.night_index.set(54);
    lab.run(ClearFilter);
    lab.run(Reset);
    lab.run(ClearFilter);
    assert_eq!(lab.g.count(Op::ClearTimecycleModifier), 0);
    assert_eq!(lab.g.night_index.get(), 54);
}

#[test]
fn night_manual_clear_respects_missing_capabilities() {
    for missing in [Op::ClearTimecycleModifier, Op::GetTimecycleModifierIndex] {
        let mut support = Support::default();
        assert!(engine::without(&mut support, missing));
        assert!(!support.has(Night) && !support.has(ClearFilter));
        assert!(support.has(Heal) && support.has(Weather));
    }
}

#[test]
fn regen_healing_jumping_and_car_actions() {
    let mut lab = Lab::ready();
    lab.deck.apply(Regen, 3);
    lab.deck.apply(HighJump, 1);
    lab.deck.apply(Move, 4);
    lab.g.bad.set(Some(Op::IsPedJumping));
    for _ in 0..64 {
        lab.tick();
    }
    assert_eq!(lab.g.health.get(), 90);
    assert_eq!(lab.g.count(Op::SetEntityVelocity), 1);
    lab.run(Heal);
    assert_eq!(lab.g.health.get(), 200);
    assert_eq!(lab.g.count(Op::ViSetPedVital), 6);
    lab.run(Fix);
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 0);
    lab.g.car.set(CAR);
    lab.tick();
    for t in [
        Fix, Wash, Doors, CloseDoors, Boost, Brake, Flip, Tyres, CarHop,
    ] {
        lab.run(t);
    }
    assert_eq!(lab.g.count(Op::SetVehicleFixed), 1);
    assert_eq!(lab.g.count(Op::SetVehicleTyreFixed), 16);
    assert_eq!(lab.g.count(Op::SetVehicleDoorOpen), 6);
    assert_eq!(lab.g.count(Op::SetVehicleForwardSpeed), 2);
    assert_eq!(lab.g.count(Op::SetEntityRotation), 1);
}

#[test]
fn cash_and_weapon_confirm_no_replay_and_loadout_snapshot() {
    let mut lab = Lab::ready();
    lab.run(Cash);
    assert_eq!(lab.g.cash_calls.get(), 0);
    lab.run(Cash);
    assert_eq!(lab.g.cash_calls.get(), 1);
    lab.tick();
    assert_eq!(lab.g.cash_calls.get(), 1);
    lab.deck.trigger(Give);
    lab.deck.disarm();
    lab.run(Give);
    assert_eq!(lab.g.given.get(), None);
    lab.deck.trigger(Give);
    lab.deck.apply(WeaponGroup, 1);
    lab.tick();
    assert_eq!(lab.g.given.get(), Some(0x63701876));
    lab.deck.trigger(Spawn);
    lab.deck.trigger(Spawn);
    lab.tick();
    assert_eq!(lab.g.spawned.get(), Some(Options::default().model().1));
    lab.deck.trigger(Cash);
    lab.deck.trigger(Cash);
    lab.run(Reset);
    assert_eq!(lab.g.cash_calls.get(), 1);
}

#[test]
fn location_history_avoids_unloaded_ground_and_uses_the_current_vehicle() {
    let mut lab = Lab::ready();
    let start = lab.g.pos.get();
    lab.run(Return);
    assert_eq!(lab.g.count(Op::SetEntityCoords), 0);
    lab.run(Mark);
    lab.run(Forward);
    assert_eq!(lab.g.pos.get(), lab.g.other.get());
    lab.run(Undo);
    assert_eq!(lab.g.pos.get(), start);
    lab.g.car.set(CAR);
    lab.tick();
    lab.run(Up);
    assert_eq!(lab.g.pos.get().z, start.z + 2.0);
    lab.run(Return);
    assert_eq!(lab.g.pos.get(), start);
    assert_eq!(&lab.g.last(Op::SetEntityCoords)[0..2], &[CAR.0, CAR.1]);
    lab.g.ground.set(None);
    lab.run(Waypoint);
    assert_eq!(lab.g.pos.get(), start);
    lab.g.ground.set(Some(10.0));
    lab.g.bad.set(Some(Op::HasCollisionLoadedAroundEntity));
    lab.run(Waypoint);
    assert_eq!(lab.g.pos.get(), start);
    lab.g.bad.set(None);
    lab.run(Waypoint);
    assert_eq!(lab.g.pos.get(), Point::new(20.0, 30.0, 11.0));
}

#[test]
fn missing_sdk_feature_is_local_and_critical_checks_fail_closed() {
    let mut s = Support::default();
    assert!(engine::without(&mut s, Op::HasEntityClearLosToEntity));
    assert!(!s.has(Strength) && s.has(Heal));
    assert!(!engine::without(&mut s, Op::IsPlayerOnline));
    let mut lab = Lab::ready();
    lab.b.setup(Mode::Ready, s);
    lab.deck.apply(Strength, 10);
    assert_eq!(lab.deck.current(Strength), 0);
    lab.deck.trigger(Heal);
    lab.now += Duration::from_secs(2);
    lab.tick();
    assert_eq!(lab.g.health.get(), 80, "timed out");
    lab.deck.trigger(Heal);
    lab.g.player.set(SECOND);
    lab.tick();
    assert_eq!(lab.g.health.get(), 80, "different player");
    lab.deck.apply(God, 1);
    lab.deck.trigger(Heal);
    lab.g.offline.set(false);
    lab.g.history.borrow_mut().clear();
    lab.tick();
    assert_eq!(lab.deck.current(God), 0);
    assert_eq!(*lab.g.history.borrow(), [(Op::IsPlayerOnline, vec![])]);
    lab.g.offline.set(true);
    lab.tick();
    assert_eq!(lab.g.health.get(), 80, "stale actions discarded");
}

#[test]
fn story_only_accepts_the_normal_desktop_data_folder() {
    let tmp = Scratch::new("profile");
    let root = &tmp.0;
    let data = root.join("data");
    let old = root.join("story-data");
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join(".story-copy-v1"), "Kestrel story save copy v1").unwrap();
    assert!(profile(root, &old, TITLE, BUILD, false).is_err());
    assert!(profile(root, &data, TITLE, BUILD, false).is_err());
    std::fs::create_dir(&data).unwrap();
    assert_eq!(
        profile(root, &data, TITLE, BUILD, false).unwrap(),
        root.join("story-tools")
    );
    assert!(profile(root, &data, TITLE, BUILD, true).is_err());
    assert!(profile(root, &data, TITLE, "other", false).is_err());
    assert!(profile(root, &data, 0, BUILD, false).is_err());
    let bench = root.join("bench");
    std::fs::create_dir(&bench).unwrap();
    assert!(profile(root, &bench, TITLE, BUILD, false).is_err());
}

#[test]
fn aim_presets_are_live_and_keep_fine_height_and_input_choices() {
    let mut lab = Lab::ready();
    lab.deck.apply(Height, 4);
    lab.deck.apply(Input, 2);
    for (preset, expected) in [(1, 2), (2, 4), (3, 8), (4, 12)] {
        lab.deck.apply(AimPreset, preset);
        assert_eq!(lab.deck.current(Strength), expected);
        assert_eq!(lab.deck.current(AimPreset), preset);
        assert_eq!(lab.deck.current(Height), 4);
        assert_eq!(lab.deck.current(Input), 2);
        assert!(lab.b.feed.active());
    }
    lab.deck.apply(Cone, 1);
    assert_eq!(lab.deck.current(AimPreset), 0);
    lab.run(AimReset);
    assert!(!lab.b.feed.active());
    lab.b.setup(Mode::Unavailable, Support::default());
    lab.deck.apply(AimPreset, 4);
    assert!(!lab.b.feed.active());
}

#[test]
fn moving_target_does_not_fall_off_the_edge_of_gentle_preset() {
    // A four-degree sweep peaks near twelve degrees/second. With a three
    // degree radius, gentle assistance could lose the target at each turn
    // and actually make following it worse than leaving the camera alone.
    for hz in [30, 60, 120, 240] {
        let mut previous = f32::INFINITY;
        for preset in 0..=4 {
            let mut lab = Lab::ready();
            lab.deck.apply(AimPreset, preset);
            let dt = Duration::from_secs_f32(1.0 / hz as f32);
            let mut yaw = 0.0;
            let mut error = 0.0;
            for i in 0..5 * hz {
                lab.now += dt;
                let wanted = 4.0 * (3.0 * i as f32 / hz as f32).sin();
                lab.g.foes.borrow_mut()[0].1 =
                    Point::new(-wanted.to_radians().tan() * 20.0, 20.0, -0.3);
                lab.g.rotation.set(Point::new(0.0, 0.0, yaw));
                lab.b.feed.poll(lab.now, true, false);
                lab.engine
                    .tick(&lab.g, &lab.b, Support::default(), true, false, lab.now);
                if let Some(d) = lab.b.feed.take(lab.now, 1, true, false) {
                    yaw += d.yaw.to_degrees();
                }
                if i >= hz {
                    error += (wanted - yaw).powi(2);
                }
            }
            let rms = (error / (4 * hz) as f32).sqrt();
            println!("aim: {hz} Hz, preset {preset}, RMS {rms:.4} deg");
            assert!(
                rms < previous,
                "preset {preset} at {hz} Hz lost the moving target"
            );
            previous = rms;
        }
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("kn-{name}-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn save(&self) -> PathBuf {
        let title = self.0.join("data/7952987A");
        let dir = title.join("saves/user/config/example~01/v47");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(title.join("storage/settings")).unwrap();
        std::fs::write(title.join("storage/settings/settings.xml"), b"<settings/>").unwrap();
        std::fs::write(title.join("settings.ini"), b"local settings").unwrap();
        std::fs::create_dir_all(title.join("temp")).unwrap();
        std::fs::write(title.join("temp/render.dmp"), b"not part of save").unwrap();
        let mut manifest = Vec::new();
        for name in ["container", "slot", "game blob"] {
            manifest.extend_from_slice(&(name.len() as u32).to_le_bytes());
            manifest.extend_from_slice(name.as_bytes());
        }
        std::fs::write(dir.join("manifest"), manifest).unwrap();
        std::fs::write(dir.join("0"), b"latest progress").unwrap();
        dir
    }

    fn copies(&self) -> Vec<PathBuf> {
        let path = self.0.join("save-backups");
        if !path.exists() || !path.is_dir() {
            return vec![];
        }
        std::fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.join("BLAKE3SUMS.txt").is_file())
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.0.parent() == std::env::temp_dir().canonicalize().ok().as_deref()
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("kn-")
            && self.0.canonicalize().ok().as_ref() == Some(&self.0)
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

impl Lab {
    fn with_save(root: &Path) -> Self {
        let b = Arc::new(Bridge::new(root.to_owned()));
        let mut lab = Self {
            g: Fixture::default(),
            deck: Deck::fixture(b.clone()),
            b,
            engine: Engine::default(),
            now: Instant::now(),
        };
        lab.tick();
        lab
    }

    fn complete_backup(&mut self) {
        let until = Instant::now() + Duration::from_secs(5);
        while self.deck.snapshot().backing_up() {
            assert!(Instant::now() < until, "backup did not finish");
            std::thread::sleep(Duration::from_millis(2));
            self.now = Instant::now();
            self.tick();
        }
        self.tick();
    }
}

#[test]
fn first_effect_waits_for_verified_backup_browsing_and_resets_do_not_copy() {
    let tmp = Scratch::new("first-effect");
    let live = tmp.save();
    let mut lab = Lab::with_save(&tmp.0);
    lab.deck.apply(Group, 1);
    lab.deck.apply(Height, 3);
    lab.deck.apply(Cone, 3);
    lab.deck.apply(Strength, usize::MAX);
    lab.run(AimReset);
    lab.run(Reset);
    lab.run(Mark);
    assert!(!tmp.0.join("save-backups").exists());
    lab.deck.apply(God, 1);
    assert!(lab.deck.snapshot().backing_up());
    assert_eq!(lab.deck.current(God), 0);
    assert_eq!(lab.g.count(Op::SetEntityInvincible), 0);
    lab.complete_backup();
    assert!(lab.deck.snapshot().backed_up());
    assert_eq!(lab.deck.current(God), 1);
    assert_ne!(lab.g.count(Op::SetEntityInvincible), 0);
    let copies = tmp.copies();
    assert_eq!(copies.len(), 1);
    let save = copies[0].join("7952987A");
    assert!(!save.join("temp").exists() && !save.join("settings.ini").exists());
    let cloned = save.join("saves/user/config/example~01/v47/0");
    assert_eq!(std::fs::read(&cloned).unwrap(), b"latest progress");
    assert_eq!(
        std::fs::read(save.join("storage/settings/settings.xml")).unwrap(),
        b"<settings/>"
    );
    std::fs::write(live.join("0"), b"new progress").unwrap();
    assert_eq!(std::fs::read(&cloned).unwrap(), b"latest progress");
    lab.run(Reset);
    lab.deck.apply(God, 1);
    lab.run(Heal);
    assert_eq!(tmp.copies(), copies);
    assert!(!tmp.0.join("story-data").exists());
    let mut next = Lab::with_save(&tmp.0);
    assert_eq!(next.deck.current(God), 0);
    next.deck.apply(AimPreset, 4);
    assert!(!next.b.feed.active());
    next.complete_backup();
    assert!(next.b.feed.active());
    assert_eq!(next.deck.current(Strength), 12);
    assert_eq!(tmp.copies().len(), 2);
    assert_eq!(std::fs::read(&cloned).unwrap(), b"latest progress");
}

#[test]
fn both_aim_paths_and_a_one_shot_must_wait_for_the_save_lock() {
    for (name, t) in [
        ("aim-control", Strength),
        ("aim-preset", AimPreset),
        ("action", Heal),
    ] {
        let tmp = Scratch::new(name);
        tmp.save();
        let mut lab = Lab::with_save(&tmp.0);
        let guard = crate::modules::xgamesave::saves_lock();
        if t == Heal {
            lab.deck.trigger(t);
        } else {
            lab.deck.apply(t, 2);
        }
        for _ in 0..3 {
            lab.tick();
        }
        assert!(lab.deck.snapshot().backing_up());
        assert!(!lab.b.feed.active());
        assert_eq!(lab.g.health.get(), 80);
        assert_eq!(lab.deck.current(Strength), 0);
        drop(guard);
        lab.complete_backup();
        assert_eq!(tmp.copies().len(), 1);
        if t == Heal {
            assert_eq!(lab.g.health.get(), 200);
        } else {
            assert!(lab.b.feed.active());
        }
    }
}

#[test]
fn grants_require_both_confirmation_and_backup_and_do_not_replay() {
    for (name, t) in [("grant-cash", Cash), ("grant-item", Give)] {
        let tmp = Scratch::new(name);
        tmp.save();
        let mut lab = Lab::with_save(&tmp.0);
        lab.run(t);
        assert!(!lab.deck.snapshot().backing_up());
        assert!(!tmp.0.join("save-backups").exists());
        lab.deck.trigger(t);
        assert!(lab.deck.snapshot().backing_up());
        lab.deck.trigger(t);
        assert_eq!(lab.g.cash_calls.get(), 0);
        assert_eq!(lab.g.given.get(), None);
        lab.complete_backup();
        lab.tick();
        assert_eq!(tmp.copies().len(), 1);
        assert_eq!(lab.g.cash_calls.get(), u32::from(t == Cash));
        assert_eq!(lab.g.given.get().is_some(), t == Give);
    }
}

#[test]
fn missing_incomplete_or_unwritable_backup_blocks_all_effects_and_allows_retry() {
    let tmp = Scratch::new("backup-errors");
    std::fs::create_dir_all(tmp.0.join("data/7952987A")).unwrap();
    let mut lab = Lab::with_save(&tmp.0);
    lab.deck.apply(Strength, 2);
    lab.complete_backup();
    assert!(!lab.b.feed.active() && !lab.deck.snapshot().backed_up());
    let live = tmp.save();
    std::fs::remove_file(live.join("0")).unwrap();
    lab.deck.trigger(Heal);
    lab.complete_backup();
    assert_eq!(lab.g.health.get(), 80);
    assert!(!lab.deck.snapshot().backed_up());
    std::fs::write(live.join("0"), b"recovered").unwrap();
    let out = tmp.0.join("save-backups");
    std::fs::remove_dir(&out).unwrap();
    std::fs::write(&out, b"blocked").unwrap();
    lab.deck.apply(God, 1);
    lab.complete_backup();
    assert_eq!(lab.deck.current(God), 0);
    lab.deck.apply(AimPreset, 4);
    lab.complete_backup();
    assert!(!lab.b.feed.active());
    lab.run(Cash);
    lab.run(Cash);
    lab.complete_backup();
    assert_eq!(lab.g.cash_calls.get(), 0);
    assert!(!lab.deck.snapshot().backed_up());
    assert_eq!(std::fs::read(&out).unwrap(), b"blocked");
    std::fs::remove_file(out).unwrap();
    lab.deck.trigger(Heal);
    lab.complete_backup();
    assert_eq!(lab.g.health.get(), 200);
    assert!(lab.deck.snapshot().backed_up());
    assert_eq!(tmp.copies().len(), 1);
}

#[test]
fn reset_scene_change_and_online_cancel_an_unfinished_request() {
    for (name, reason) in [
        ("cancel", 0),
        ("switch", 1),
        ("offline", 2),
        ("late", 3),
        ("clear-aim", 4),
    ] {
        let tmp = Scratch::new(name);
        tmp.save();
        let mut lab = Lab::with_save(&tmp.0);
        let guard = crate::modules::xgamesave::saves_lock();
        lab.deck.apply(AimPreset, 4);
        assert!(lab.deck.snapshot().backing_up());
        match reason {
            0 => lab.deck.trigger(Reset),
            1 => lab.g.player.set(SECOND),
            2 => lab.g.offline.set(false),
            3 => lab.now += Duration::from_secs(9),
            _ => lab.deck.trigger(AimReset),
        }
        lab.tick();
        assert!(!lab.deck.snapshot().backing_up());
        drop(guard);
        let until = Instant::now() + Duration::from_secs(5);
        while tmp.copies().is_empty() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
        }
        lab.g.offline.set(true);
        lab.g.player.set(PLAYER);
        lab.tick();
        assert!(!lab.b.feed.active());
        assert!(!lab.deck.snapshot().backed_up());
        assert_eq!(lab.deck.current(Strength), 0);
    }
}

#[test]
fn snapshot_skips_abandoned_versions_and_rejects_a_damaged_manifest() {
    let tmp = Scratch::new("partial");
    let live = tmp.save();
    let unfinished = live.with_file_name("v48.new");
    std::fs::create_dir(&unfinished).unwrap();
    std::fs::write(unfinished.join("0"), b"incomplete").unwrap();
    let mut lab = Lab::with_save(&tmp.0);
    lab.deck.apply(Weather, 1);
    lab.complete_backup();
    assert_eq!(lab.deck.current(Weather), 1);
    assert_eq!(tmp.copies().len(), 1);
    assert!(
        !tmp.copies()[0]
            .join("7952987A/saves/user/config/example~01/v48.new")
            .exists()
    );
    assert!(unfinished.join("0").exists());
    std::fs::write(live.join("manifest"), b"truncated").unwrap();
    let mut next = Lab::with_save(&tmp.0);
    next.deck.apply(Weather, 1);
    next.complete_backup();
    assert_eq!(next.deck.current(Weather), 0);
    assert!(!next.deck.snapshot().backed_up());
    assert_eq!(tmp.copies().len(), 1);
}

#[test]
fn every_enabled_effect_and_mutating_action_reaches_the_same_backup_gate() {
    let tmp = Scratch::new("gate-coverage");
    std::fs::create_dir_all(tmp.0.join("data/7952987A")).unwrap();
    std::fs::write(tmp.0.join("save-backups"), b"read only fixture").unwrap();
    let mut count = 0;
    for &tool in Tool::ALL {
        let mut lab = Lab::with_save(&tmp.0);
        if tool.action() {
            if matches!(tool, Reset | AimReset | Mark | TrainingPage) {
                continue;
            }
            if tool.edits_training() {
                lab.deck.apply(Group, catalog::TRAINING_TAB);
                let mut v = training::Readout::sample(PLAYER);
                v.undo = true;
                lab.b.finish(
                    bridge::Scene {
                        mode: Mode::Ready,
                        player: PLAYER,
                        training: Some(v),
                        ..Default::default()
                    },
                    None,
                    lab.now,
                );
                if tool == TrainApply {
                    lab.deck.apply(TrainPower, 4);
                }
            }
            lab.deck.trigger(tool);
            if tool.confirm() {
                assert!(!lab.deck.snapshot().backing_up());
                lab.deck.trigger(tool);
            }
        } else {
            let mut o = Options::default();
            if !o.set(tool, 1) || o.active() == 0 {
                continue;
            }
            lab.deck.apply(tool, 1);
        }
        assert!(lab.deck.snapshot().backing_up(), "{tool:?}");
        lab.complete_backup();
        let (options, job) = lab.b.begin();
        assert_eq!(options.active(), 0, "{tool:?}");
        assert!(job.is_none() && !lab.b.feed.active());
        assert!(!lab.deck.snapshot().backed_up());
        count += 1;
    }
    println!("PASS {count} effect/action routes fail closed on backup I/O error");
    assert!(count >= 45);
}

#[cfg(feature = "diagnostics")]
#[test]
#[ignore = "explicitly supplied copy of a save under the test scratch directory"]
fn offline_save_copy_rehearsal() {
    let base = std::env::temp_dir().canonicalize().unwrap();
    let dir = base.join("story-backup-fixture");
    assert_eq!(dir.canonicalize().unwrap(), dir);
    assert_eq!(
        std::fs::read(dir.join("fixture-only")).unwrap(),
        b"local test copy"
    );
    let mut lab = Lab::with_save(&dir);
    let start = Instant::now();
    lab.deck.apply(Strength, 4);
    assert!(lab.deck.snapshot().backing_up());
    assert!(!lab.b.feed.active());
    lab.complete_backup();
    assert!(lab.deck.snapshot().backed_up() && lab.b.feed.active());
    lab.run(Reset);
    lab.deck.apply(God, 1);
    assert_eq!(lab.deck.current(God), 1);
    let count = std::fs::read_dir(dir.join("save-backups")).unwrap().count();
    assert_eq!(count, 1);
    println!(
        "PASS copied save checkpoint before first effect; reset and re-enable: one snapshot; elapsed={:?}",
        start.elapsed()
    );
}
