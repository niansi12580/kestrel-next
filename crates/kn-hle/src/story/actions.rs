//! One-shot story actions, only on the SDK script fiber.
use super::bridge::{Job, Reply, Scene};
use super::catalog::{Options, SLOTS, STEPS, Tool, Tool::*};
use super::native::{Calls, Entity, Game, Point};

pub(super) fn repair(g: &impl Game, car: Entity) {
    g.set_vehicle_fixed(car);
    g.set_vehicle_engine_health(car, 1000.0);
    g.set_vehicle_body_health(car, 1000.0);
    g.set_vehicle_petrol_tank_health(car, 1000.0);
    g.set_vehicle_dirt_level(car, 0.0);
    tyres(g, car);
}

fn tyres(g: &impl Game, car: Entity) {
    for wheel in 0..8 {
        g.set_vehicle_tyre_fixed(car, wheel);
    }
}

pub(super) fn lift(g: &impl Game, mover: Entity, speed: f32, up: f32) -> bool {
    let dir = g.get_entity_forward_vector(mover);
    if !dir.sane() || dir.x.abs() > 1.01 || dir.y.abs() > 1.01 || !speed.is_finite() {
        return false;
    }
    g.set_entity_velocity(mover, Point::new(dir.x * speed, dir.y * speed, up));
    true
}

pub(super) fn charge(g: &impl Game, player: Entity) {
    g.vi_charge_special_ability(player, 0, 100.0, true, false);
}

fn heal(g: &impl Game, player: Entity) -> bool {
    let max = g.get_entity_max_health(player, false);
    if max <= 0 {
        return false;
    }
    g.set_entity_health(player, max, Entity::default(), false, false);
    for vital in 0..6 {
        let value = g.vi_get_ped_vital_max(player, vital);
        if value > 0.0 && value.is_finite() {
            g.vi_set_ped_vital(player, value, vital);
        }
    }
    g.restore_ped_stamina(player, 100.0);
    charge(g, player);
    g.get_entity_health(player) >= max
}

pub(super) fn wallet(g: &impl Game, player: Entity) -> Option<i32> {
    let inv = g.inventory_get_inventory_id_from_ped(player);
    if inv == 0 || inv == -1 {
        return None;
    }
    let count = g.inventory_get_inventory_item_count_with_itemid(inv, 0x7C407083, true);
    (count >= 0).then_some(count)
}

fn result(ok: bool) -> Reply {
    if ok { Reply::Done } else { Reply::Refused }
}

fn car_action(g: &impl Game, t: Tool, car: Entity) -> Reply {
    if !car.valid() {
        return Reply::EnterCar;
    }
    match t {
        Fix => repair(g, car),
        Wash => g.set_vehicle_dirt_level(car, 0.0),
        Tyres => tyres(g, car),
        Doors => {
            for door in 0..6 {
                g.set_vehicle_door_open(car, door, false, false);
            }
        }
        CloseDoors => g.set_vehicle_doors_shut(car, false),
        Flip => {
            let rot = g.get_entity_rotation(car, 2);
            if !rot.sane() {
                return Reply::Refused;
            }
            g.set_entity_rotation(car, Point::new(0.0, 0.0, rot.z), 2, true);
        }
        Boost => {
            let speed = g.get_entity_speed(car);
            if !(0.0..100.0).contains(&speed) {
                return Reply::Refused;
            }
            g.set_vehicle_forward_speed(car, (speed + 20.0).min(100.0), false);
        }
        Brake => {
            g.set_vehicle_forward_speed(car, 0.0, false);
            g.set_entity_velocity(car, Point::default());
        }
        CarHop => return result(lift(g, car, g.get_entity_speed(car).clamp(0.0, 80.0), 9.0)),
        _ => return Reply::Refused,
    }
    Reply::Done
}

#[derive(Default)]
pub(super) struct Places {
    marks: [Option<Point>; SLOTS],
    previous: Option<Point>,
}

impl Places {
    pub fn update_status(&self, s: &mut Scene) {
        s.marked = self.marks.iter().enumerate().fold(0, |mask, (slot, pos)| {
            mask | (u8::from(pos.is_some()) << slot)
        });
        s.undo = self.previous.is_some();
    }

    pub fn run(&mut self, g: &impl Game, job: Job, s: Scene, current: Options) -> Reply {
        let player = s.player;
        let o = job.options;
        match job.tool {
            Heal => return result(heal(g, player)),
            Launch => {
                if s.car.valid() || !g.is_ped_on_foot(player) {
                    return Reply::OnFoot;
                }
                return result(lift(g, player, 0.0, 16.0));
            }
            Clear | SetWanted => {
                let stars = if job.tool == Clear {
                    0
                } else {
                    o.at(WantedLevel) as i32 + 1
                };
                if stars > 0 && current.on(Never) {
                    return Reply::DisableNever;
                }
                g.clear_player_wanted_level(player);
                if stars > 0 {
                    g.vi_raise_player_wanted_level(player, stars);
                }
                return result(g.get_player_wanted_level(player) == stars);
            }
            SetClock => g.set_clock_time(o.at(Clock) as i32, 0, 0, false),
            Lightning => g.force_lightning_flash(),
            Cash => {
                return if g.cash() {
                    Reply::Requested
                } else {
                    Reply::Refused
                };
            }
            Give => return result(g.give(player, o.weapon().1)),
            Spawn => {
                let pos =
                    g.get_offset_from_entity_in_world_coords(player, Point::new(0.0, 7.0, 0.0));
                let heading = g.get_entity_heading(player);
                return result(
                    pos.sane() && heading.is_finite() && g.spawn(o.model().1, pos, heading),
                );
            }
            t if t.for_car() => return car_action(g, t, s.car),
            Mark | Return | Undo | Waypoint | Forward | Up => {
                let mover = if s.car.valid() { s.car } else { player };
                return self.travel(g, mover, job.tool, o);
            }
            _ => return Reply::Refused,
        }
        Reply::Done
    }

    fn travel(&mut self, g: &impl Game, mover: Entity, t: Tool, o: Options) -> Reply {
        let from = g.get_entity_coords(mover, false);
        if !from.sane() {
            return Reply::Refused;
        }
        let slot = o.at(Slot);
        let to = match t {
            Mark => {
                self.marks[slot] = Some(from);
                return Reply::Done;
            }
            Return | Undo => {
                let pos = if t == Undo {
                    self.previous
                } else {
                    self.marks[slot]
                };
                let Some(p) = pos else { return Reply::NoSpot };
                p
            }
            Waypoint => {
                if !g.is_waypoint_active() {
                    return Reply::NoWaypoint;
                }
                let mut p = g.get_waypoint_coords();
                p.z = from.z;
                // Never suspend a character over an unstreamed destination.
                if !p.sane()
                    || from.distance_sq(p) > 90.0 * 90.0
                    || !g.has_collision_loaded_around_entity(mover)
                {
                    return Reply::NoGround;
                }
                let Some(z) = g.ground(p) else {
                    return Reply::NoGround;
                };
                if !z.is_finite() || (z - from.z).abs() > 45.0 {
                    return Reply::NoGround;
                }
                p.z = z + 1.0;
                p
            }
            Forward => g.get_offset_from_entity_in_world_coords(
                mover,
                Point::new(0.0, STEPS[o.at(Step)] as f32, 0.0),
            ),
            Up => Point::new(from.x, from.y, from.z + 2.0),
            _ => return Reply::Refused,
        };
        if !to.sane() {
            return Reply::Refused;
        }
        g.request_collision_at_coord(to);
        g.set_entity_coords(mover, to, false, false, false, false, -1.0);
        let actual = g.get_entity_coords(mover, false);
        if !actual.sane()
            || actual.distance_sq(to) > 9.0
            || from.distance_sq(to) > 0.25 && from.distance_sq(actual) < 0.01
        {
            return Reply::Refused;
        }
        self.previous = Some(from);
        Reply::Done
    }
}
