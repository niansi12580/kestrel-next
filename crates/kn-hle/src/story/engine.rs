use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::actions::{Places, wallet};
use super::aim::Tracker;
use super::bridge::{Bridge, Mode, Reply, Scene, Support};
use super::catalog::Tool::*;
use super::effects::Effects;
use super::native::{Calls, Entity, Game, Op};

// An unavailable optional native should not disable unrelated controls.
// Missing scene/identity checks, however, make the entire profile unavailable.
pub(super) fn without(s: &mut Support, op: Op) -> bool {
    use Op::*;
    s.block(match op {
        PlayerPedId
        | DoesEntityExist
        | IsEntityDead
        | IsScreenFadedIn
        | IsPlayerSwitchInProgress
        | IsPlayerOnline
        | GetVehiclePedIsUsing
        | GetEntityHealth
        | GetPlayerWantedLevel
        | GetClockHours
        | GetClockMinutes => return false,
        GetPlayerIndex | ViPlayerCharacter | CharacterId | CharacterRank | SetCharacterRank
        | GetAttributeRank | SetAttributeBaseRank | StatIdValid | StatIdGetInt | StatIdSetInt => {
            super::catalog::TRAINING_TOOLS
        }
        GetEntityCoords => &[Strength, Mark, Return, Undo, Forward, Up, Waypoint],
        SetEntityCoords | RequestCollisionAtCoord => &[Return, Undo, Forward, Up, Waypoint],
        GetOffsetFromEntityInWorldCoords => &[Forward, Spawn],
        GetEntityForwardVector => &[HighJump, Launch, CarHop],
        SetEntityVelocity => &[HighJump, Launch, CarHop, Brake],
        GetEntityRotation | SetEntityRotation => &[Flip],
        GetEntitySpeed => &[Boost, CarHop],
        GetEntityHeading => &[Spawn],
        SetEntityInvincible | SetEntityCanBeDamaged | GetEntityCanBeDamaged => &[God, CarGod],
        IsEntityVisible => &[Ghost, CarGhost, Strength],
        SetEntityVisible => &[Ghost, CarGhost],
        GetEntityMaxHealth | SetEntityHealth => &[Regen, Heal],
        ViGetPedVitalMax | ViSetPedVital => &[Heal],
        ClearPlayerWantedLevel => &[Clear, Never, SetWanted],
        SetDisablePlayerWantedLevel | GetMaxWantedLevel | SetMaxWantedLevel => &[Never],
        SetPoliceIgnorePlayer => &[Police],
        SetEveryoneIgnorePlayer => &[Everyone],
        ViRaisePlayerWantedLevel => &[SetWanted],
        SetPedCanRagdoll => &[Stable],
        RestorePedStamina => &[Heal, Stamina],
        SetPedMoveRateOverride => &[Move],
        ViChargeSpecialAbility => &[Heal, Focus],
        ViGetPlayerSpecialAbilityAmount => &[Focus],
        SetPedInfiniteAmmoClip => &[Ammo],
        IsPedJumping => &[HighJump],
        IsPedRunningMobilePhoneTask
        | GetVehicleBodyHealth
        | GetVehicleEngineHealth
        | GetVehiclePetrolTankHealth
        | IsVehicleTyreBurst => &[AutoFix],
        SetVehicleFixed
        | SetVehicleEngineHealth
        | SetVehicleBodyHealth
        | SetVehiclePetrolTankHealth => &[Fix, AutoFix],
        SetVehicleDirtLevel => &[Fix, AutoFix, Wash],
        SetVehicleTyreFixed => &[Fix, AutoFix, Tyres],
        SetVehicleTyresCanBurst | GetVehicleTyresCanBurst | SetVehicleCanBeVisiblyDamaged => {
            &[CarGod]
        }
        SetVehicleCheatPowerIncrease => &[Torque],
        SetVehicleForwardSpeed => &[Boost, Brake],
        SetVehicleDoorsShut => &[CloseDoors],
        SetVehicleDoorOpen => &[Doors],
        SetAllRandomPedsFleeThisFrame => &[Flee],
        SetCreateRandomCops => &[NoCops],
        SetGravityLevel => &[Gravity],
        SetTimeScale => &[Slow],
        SetClockTime => &[SetClock],
        PauseClock => &[Freeze],
        SetWeatherType | ClearWeatherTypePersist => &[Weather],
        ForceLightningFlash => &[Lightning],
        GetGameplayCamCoord
        | GetGameplayCamRot
        | GetGameplayCamFov
        | IsAimCamActive
        | IsGameplayCamRendering
        | IsEntityOnScreen
        | HasEntityClearLosToEntity
        | IsPedInCombat
        | IsPedAPlayer
        | IsPedHuman
        | IsCinematicCamRendering => &[Strength],
        IsWaypointActive | GetWaypointCoords | HasCollisionLoadedAroundEntity | Ground => {
            &[Waypoint]
        }
        SetTransitionTimecycleModifier => &[Night],
        ClearTimecycleModifier | GetTimecycleModifierIndex => &[Night, ClearFilter],
        IsPedOnFoot => &[HighJump, Move, Launch, Strength],
        SetRandomVehicleDensityMultiplierThisFrame
        | SetVehicleDensityMultiplierThisFrame
        | SetParkedVehicleDensityMultiplierThisFrame => &[Traffic],
        SetPedDensityMultiplierThisFrame | SetScenarioPedDensityMultiplierThisFrame => &[Peds],
        SetPedCanBeKnockedOffVehicle => &[Belt],
        InventoryGetInventoryIdFromPed | InventoryGetInventoryItemCountWithItemid => &[Cash],
    });
    true
}

#[derive(Default)]
pub(super) struct Engine {
    effects: Effects,
    training: super::training::Desk,
    places: Places,
    tracker: Tracker,
    scene: Scene,
    last_check: Option<Instant>,
    next_log: Option<Instant>,
    reported_frames: u64,
}

impl Engine {
    #[cfg(test)]
    pub(super) fn training_view_for_test(&self) -> Option<super::training::Readout> {
        self.scene.training
    }

    pub fn tick(
        &mut self,
        g: &impl Game,
        b: &Bridge,
        support: Support,
        live: bool,
        menu: bool,
        now: Instant,
    ) {
        let (o, job) = b.begin();
        let active = o.active() > 0;

        // Disabled and outside the menu: only check availability a few times
        // per second. A reset must still release effects on the very next tick.
        if !active
            && !menu
            && job.is_none()
            && !self.effects.engaged()
            && self
                .last_check
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(250))
        {
            return;
        }
        self.last_check = Some(now);

        if g.is_player_online() {
            if self.scene.mode != Mode::OfflineOnly {
                b.setup(Mode::OfflineOnly, support);
                self.tracker.clear();
                self.training.clear();
                self.effects = Effects::default();
                self.places = Places::default();
                self.scene = Scene {
                    mode: Mode::OfflineOnly,
                    ..Scene::default()
                };
                tracing::warn!("story: suspended outside offline mode");
            }
            return;
        }

        let player = if live && g.is_screen_faded_in() && !g.is_player_switch_in_progress() {
            g.player_ped_id()
        } else {
            Entity::default()
        };

        if !player.valid() || !g.does_entity_exist(player) || g.is_entity_dead(player) {
            self.tracker.clear();
            b.feed.cancel();
            self.effects.release(g);
            // Suspend the floor on a plain pause/map; a fade, death, switch
            // or reload drops it. Revalidate everything before resuming.
            if !live
                && self.training.locked()
                && g.is_screen_faded_in()
                && !g.is_player_switch_in_progress()
            {
                self.training.suspend();
            } else {
                self.training.clear();
            }
            self.scene = Scene {
                mode: Mode::Loading,
                ..Scene::default()
            };
            b.finish(self.scene, None, now);
            return;
        }

        let mut car = g.get_vehicle_ped_is_using(player, false);
        if car.valid() && !g.does_entity_exist(car) {
            car = Entity::default();
        }
        if player != self.scene.player {
            self.training.check_player(player);
            self.tracker.clear();
            b.feed.cancel();
            if self.scene.mode != Mode::Ready {
                tracing::info!("story: gameplay ready");
            }
        }
        self.scene.player = player;
        self.scene.car = car;
        self.scene.mode = Mode::Ready;

        if active || self.effects.engaged() {
            self.effects.tick(g, player, car, o, now);
        }
        if o.on(Strength)
            && !car.valid()
            && !menu
            && job.is_none()
            && let Some(epoch) = b.feed.epoch(now)
        {
            let step = self.tracker.track(g, player, o, epoch, now);
            b.feed.send(now, epoch, step);
        } else {
            self.tracker.clear();
            b.feed.cancel();
        }

        if self.next_log.is_none_or(|t| now >= t) && self.tracker.frames != self.reported_frames {
            tracing::info!(
                aim_frames = self.tracker.frames,
                scans = self.tracker.scans,
                on_screen = self.tracker.checks.on_screen,
                in_cone = self.tracker.checks.in_cone,
                visible_npc = self.tracker.checks.visible_npc,
                in_combat = self.tracker.checks.in_combat,
                clear_los = self.tracker.checks.clear_los,
                targets = self.tracker.acquired,
                applied = b.feed.applied.load(Ordering::Relaxed),
                "story: extra aim totals"
            );
            self.next_log = Some(now + Duration::from_secs(10));
            self.reported_frames = self.tracker.frames;
        }

        self.places.update_status(&mut self.scene);
        self.scene.night_busy = self.effects.filter_busy();
        if menu || job.is_some() {
            self.scene.health = g.get_entity_health(player);
            self.scene.stars = g.get_player_wanted_level(player);
            self.scene.hour = g.get_clock_hours();
            self.scene.minute = g.get_clock_minutes();
            self.scene.wallet = if support.has(Cash) {
                wallet(g, player)
            } else {
                None
            };
        }
        let training_job = job.filter(|r| r.tool.edits_training());
        let epoch = b.training_epoch();
        let page = menu
            && b.story_visible()
            && o.at(Group) == super::catalog::TRAINING_TAB
            && support.has(TrainMax);
        let requested = training_job.filter(|r| support.has(r.tool) && r.valid(now, player, car));
        let (view, training_reply) = self.training.tick(g, player, page, requested, epoch, now);
        self.scene.training = view;
        self.scene.training_epoch = epoch;
        self.scene.discovery = self.training.discovery();
        self.scene.training_fault = self.training.faulted();
        // Some SDK calls yield for several game frames. Do no further native
        // work on those handles after the call. Revalidate on the next tick.
        let reply = job.map(|request| {
            if !support.has(request.tool) || !request.valid(now, player, car) {
                return Reply::Stale;
            }
            if request.tool.edits_training() {
                return training_reply.unwrap_or(Reply::Stale);
            }
            if request.tool == ClearFilter {
                self.effects.clear_screen_filter(g);
                self.scene.night_busy = false;
                return Reply::Done;
            }
            self.places.run(g, request, self.scene, o)
        });
        b.finish(self.scene, reply, now);
    }
}
