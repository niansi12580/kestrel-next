//! Continuous effects. Reconcile the last applied state with the UI choices
//! on a game tick, restoring the previous actor/vehicle before retargeting.
use super::actions::{charge, lift, repair};
use super::catalog::{DENSITY, FLOW, HEALTH_S, Options, POWER, SPEEDS, Tool::*, WEATHER};
use super::native::{Calls, Entity, Game};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Actor {
    id: Entity,
    damage: Option<bool>,
    visible: Option<bool>,
    tyres: Option<bool>,
}

impl Actor {
    fn protect(&mut self, g: &impl Game, car: bool) {
        let e = self.id;
        self.damage
            .get_or_insert_with(|| g.get_entity_can_be_damaged(e));
        g.set_entity_invincible(e, true);
        g.set_entity_can_be_damaged(e, false);
        if car {
            self.tyres
                .get_or_insert_with(|| g.get_vehicle_tyres_can_burst(e));
            g.set_vehicle_can_be_visibly_damaged(e, false);
            g.set_vehicle_tyres_can_burst(e, false);
        }
    }

    fn unprotect(&mut self, g: &impl Game) {
        if let Some(damage) = self.damage.take() {
            g.set_entity_invincible(self.id, !damage);
            g.set_entity_can_be_damaged(self.id, damage);
        }
        if let Some(burst) = self.tyres.take() {
            g.set_vehicle_can_be_visibly_damaged(self.id, true);
            g.set_vehicle_tyres_can_burst(self.id, burst);
        }
    }

    fn hide(&mut self, g: &impl Game) {
        self.visible
            .get_or_insert_with(|| g.is_entity_visible(self.id));
        g.set_entity_visible(self.id, false);
    }

    fn show(&mut self, g: &impl Game) {
        if let Some(visible) = self.visible.take() {
            g.set_entity_visible(self.id, visible);
        }
    }
}

#[derive(Default)]
pub(super) struct Effects {
    player: Actor,
    vehicle: Actor,
    last: Options,
    saved_cap: Option<i32>,
    next: Option<Instant>,
    regen_tick: Option<Instant>,
    regen_rest: f32,
    jumping: bool,
    night_filter: Option<i32>,
}

impl Effects {
    pub fn engaged(&self) -> bool {
        self.last.active() > 0
    }

    fn release_player(&mut self, g: &impl Game, next: Options) {
        let p = self.player.id;
        let prev = self.last;
        let off = |t| prev.on(t) && !next.on(t);
        if off(God) {
            self.player.unprotect(g);
        }
        if off(Ghost) {
            self.player.show(g);
        }
        if off(Never) {
            g.set_disable_player_wanted_level(p, false);
        }
        if off(Police) {
            g.set_police_ignore_player(p, false);
        }
        if off(Everyone) {
            g.set_everyone_ignore_player(p, false);
        }
        if off(Stable) {
            g.set_ped_can_ragdoll(p, true);
        }
        if off(Ammo) {
            g.set_ped_infinite_ammo_clip(p, false);
        }
        if off(Move) {
            g.set_ped_move_rate_override(p, 1.0);
        }
        if off(Belt) {
            g.set_ped_can_be_knocked_off_vehicle(p, 0);
        }
    }

    fn release_car(&mut self, g: &impl Game, next: Options) {
        if self.last.on(CarGod) && !next.on(CarGod) {
            self.vehicle.unprotect(g);
        }
        if self.last.on(CarGhost) && !next.on(CarGhost) {
            self.vehicle.show(g);
        }
        if self.last.on(Torque) && !next.on(Torque) {
            g.set_vehicle_cheat_power_increase(self.vehicle.id, 1.0);
        }
    }

    fn switch(&mut self, g: &impl Game, player: Entity, car: Entity, o: Options) -> bool {
        let changed = self.player.id != player;
        let swapped = self.vehicle.id != car;
        if changed {
            if self.player.id.valid() && g.does_entity_exist(self.player.id) {
                self.release_player(g, Options::default());
            }
            self.player = Actor {
                id: player,
                ..Actor::default()
            };
            self.jumping = false;
            self.regen_rest = 0.0;
            self.regen_tick = None;
        } else if self.last != o && player.valid() {
            self.release_player(g, o);
        }
        if swapped {
            if self.vehicle.id.valid() && g.does_entity_exist(self.vehicle.id) {
                self.release_car(g, Options::default());
            }
            self.vehicle = Actor {
                id: car,
                ..Actor::default()
            };
        } else if self.last != o && car.valid() {
            self.release_car(g, o);
        }
        changed || swapped
    }

    fn regen(&mut self, g: &impl Game, rate: i32, now: Instant) {
        if rate <= 0 {
            self.regen_tick = None;
            self.regen_rest = 0.0;
            return;
        }
        let Some(at) = self.regen_tick.replace(now) else {
            return;
        };
        let elapsed = now.saturating_duration_since(at).as_secs_f32().min(0.1);
        self.regen_rest += elapsed * rate as f32;
        if self.regen_rest < 1.0 {
            return;
        }
        let n = self.regen_rest as i32;
        self.regen_rest -= n as f32;
        let p = self.player.id;
        let hp = g.get_entity_health(p);
        let max = g.get_entity_max_health(p, false);
        if hp > 0 && hp < max {
            g.set_entity_health(
                p,
                hp.saturating_add(n).min(max),
                Entity::default(),
                false,
                false,
            );
        }
    }

    fn player_tick(&mut self, g: &impl Game, o: Options, refresh: bool, now: Instant) {
        let p = self.player.id;
        if refresh {
            if o.on(God) {
                self.player.protect(g, false);
            }
            if o.on(Ghost) {
                self.player.hide(g);
            }
            if o.on(Police) {
                g.set_police_ignore_player(p, true);
            }
            if o.on(Everyone) {
                g.set_everyone_ignore_player(p, true);
            }
            if o.on(Stable) {
                g.set_ped_can_ragdoll(p, false);
            }
            if o.on(Ammo) {
                g.set_ped_infinite_ammo_clip(p, true);
            }
            if o.on(Stamina) {
                g.restore_ped_stamina(p, 100.0);
            }
            if o.on(Focus) && g.vi_get_player_special_ability_amount(p, 0) < 100.0 {
                charge(g, p);
            }
            if o.on(Belt) {
                g.set_ped_can_be_knocked_off_vehicle(p, 1);
            }
        }
        if o.on(Never) {
            g.clear_player_wanted_level(p);
            g.set_disable_player_wanted_level(p, true);
        }
        if o.on(Flee) {
            g.set_all_random_peds_flee_this_frame(p);
        }
        let foot =
            !self.vehicle.id.valid() && (o.on(Move) || o.on(HighJump)) && g.is_ped_on_foot(p);
        if foot && o.on(Move) {
            g.set_ped_move_rate_override(p, SPEEDS[o.at(Move)]);
        }
        let jumping = foot && o.on(HighJump) && g.is_ped_jumping(p);
        if jumping && !self.jumping {
            lift(g, p, 8.0, 16.0);
        }
        self.jumping = jumping;
        self.regen(g, HEALTH_S[o.at(Regen)], now);
    }

    fn car_tick(&mut self, g: &impl Game, o: Options, refresh: bool) {
        let v = self.vehicle.id;
        if !v.valid() {
            return;
        }
        if o.on(Torque) {
            g.set_vehicle_cheat_power_increase(v, POWER[o.at(Torque)]);
        }
        if refresh {
            if o.on(CarGod) {
                self.vehicle.protect(g, true);
            }
            if o.on(CarGhost) {
                self.vehicle.hide(g);
            }
            if o.on(AutoFix) {
                repair(g, v);
            }
        }
    }

    fn world(&mut self, g: &impl Game, o: Options, refresh: bool) {
        if refresh {
            if o.on(Never) {
                self.saved_cap
                    .get_or_insert_with(|| g.get_max_wanted_level().clamp(0, 5));
                g.set_max_wanted_level(0);
            } else if let Some(saved) = self.saved_cap.take() {
                g.set_max_wanted_level(saved);
            }
            if o.on(NoCops) || self.last.on(NoCops) {
                g.set_create_random_cops(!o.on(NoCops));
            }
            if o.on(Weather) {
                g.set_weather_type(
                    joaat(WEATHER[o.at(Weather)].0),
                    true,
                    true,
                    true,
                    0.0,
                    true,
                    false,
                );
            } else if self.last.on(Weather) {
                g.clear_weather_type_persist();
            }
            if o.on(Night) {
                let index = g.get_timecycle_modifier_index();
                if self.night_filter != Some(index) {
                    self.night_filter = None;
                    if index < 0 {
                        g.set_transition_timecycle_modifier(
                            joaat("EquipmentNightVision") as i32,
                            0.0,
                        );
                        let ours = g.get_timecycle_modifier_index();
                        if ours >= 0 {
                            self.night_filter = Some(ours);
                        }
                    }
                }
            } else if let Some(index) = self.night_filter.take()
                && g.get_timecycle_modifier_index() == index
            {
                g.clear_timecycle_modifier();
            }
        }
        if o.at(Gravity) != self.last.at(Gravity) {
            g.set_gravity_level(o.at(Gravity) as i32);
        }
        if o.on(Freeze) != self.last.on(Freeze) {
            g.pause_clock(o.on(Freeze), false);
        }
        if o.on(Slow) || self.last.on(Slow) {
            g.set_time_scale(FLOW[o.at(Slow)]);
        }
        if o.on(Peds) {
            let factor = DENSITY[o.at(Peds)];
            g.set_ped_density_multiplier_this_frame(factor);
            g.set_scenario_ped_density_multiplier_this_frame(factor);
        }
        if o.on(Traffic) {
            let factor = DENSITY[o.at(Traffic)];
            g.set_vehicle_density_multiplier_this_frame(factor);
            g.set_random_vehicle_density_multiplier_this_frame(factor);
            g.set_parked_vehicle_density_multiplier_this_frame(factor);
        }
    }

    pub fn tick(&mut self, g: &impl Game, p: Entity, car: Entity, o: Options, now: Instant) {
        let switched = self.switch(g, p, car, o);
        let refresh = switched || self.last != o || self.next.is_none_or(|at| now >= at);
        if refresh {
            self.next = Some(now + Duration::from_millis(400));
        }
        self.world(g, o, refresh);
        self.player_tick(g, o, refresh, now);
        self.car_tick(g, o, refresh);
        self.last = o;
    }

    pub fn filter_busy(&self) -> bool {
        self.last.on(Night) && self.night_filter.is_none()
    }

    pub fn release(&mut self, g: &impl Game) {
        if self.last.active() > 0 {
            self.switch(g, Entity::default(), Entity::default(), Options::default());
            self.world(g, Options::default(), true);
        }
        *self = Self::default();
    }
}

fn joaat(key: &str) -> u32 {
    let mut h = 0u32;
    for b in key.bytes() {
        h = h.wrapping_add(b.to_ascii_lowercase().into());
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}
