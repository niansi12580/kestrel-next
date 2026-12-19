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
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            history: RefCell::default(),
            player: Cell::new(PLAYER),
            car: Cell::default(),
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
            | GetEntityCanBeDamaged
            | GetVehicleTyresCanBurst => 1,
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
            GetTimecycleModifierIndex => {
                if self.count(SetTransitionTimecycleModifier) > 0 {
                    34
                } else {
                    u32::MAX as u64
                }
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

#[test]
fn actor_vehicle_and_world_restore_only_on_release_or_identity_change() {
    let mut lab = Lab::ready();
    lab.g.car.set(CAR);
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
fn a_regular_data_folder_cannot_enable_the_story_profile() {
    let tmp = std::env::temp_dir().join(format!("kn-story-profile-{}", std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    let root = tmp.canonicalize().unwrap();
    let data = root.join("story-data");
    std::fs::create_dir(&data).unwrap();
    assert!(profile(&root, &data, TITLE, BUILD, false).is_err());
    let marker = data.join(".story-copy-v1");
    std::fs::write(&marker, MARKER).unwrap();
    assert!(profile(&root, &data, TITLE, BUILD, false).is_ok());
    assert!(profile(&root, &root.join("data"), TITLE, BUILD, false).is_err());
    assert!(profile(&root, &data, TITLE, BUILD, true).is_err());
    assert!(profile(&root, &data, TITLE, "other", false).is_err());
    assert!(profile(&root, &data, 0, BUILD, false).is_err());
    std::fs::remove_file(marker).unwrap();
    std::fs::remove_dir(data).unwrap();
    std::fs::remove_dir(root).unwrap();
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
