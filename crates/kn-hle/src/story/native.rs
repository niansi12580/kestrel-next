//! Typed subset of the public ViceHook 0.15 SDK, for its script thread only.
//! Native names and IDs adapted from GTA VI NativeDB (CC BY 4.0);
//! attribution and changes in THIRD-PARTY-NOTICES.md. No arbitrary calls or console.

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Entity(pub u64, pub u64);

impl Entity {
    pub fn valid(self) -> bool {
        self != Self::default()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Point {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pad: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z, pad: 0.0 }
    }
    pub fn sane(self) -> bool {
        self.x.abs() < 100_000.0 && self.y.abs() < 100_000.0 && self.z.abs() < 20_000.0
    }
    pub fn distance_sq(self, other: Self) -> f32 {
        (self.x - other.x).powi(2) + (self.y - other.y).powi(2) + (self.z - other.z).powi(2)
    }
}

const _: () = assert!(size_of::<Entity>() == 16 && size_of::<Point>() == 16);

/// Argument cells are in SDK order, not Rust's implementation-defined enum layout.
#[derive(Default)]
pub(super) struct Args {
    data: [u64; 16],
    len: usize,
}

impl Args {
    pub(super) fn push(&mut self, word: u64) {
        self.data[self.len] = word;
        self.len += 1;
    }
    pub fn with_point(point: Point) -> Self {
        let mut args = Self::default();
        point.encode(&mut args);
        args
    }
    pub fn cells(&self) -> &[u64] {
        &self.data[..self.len]
    }
}

trait Value: Sized {
    fn encode(self, args: &mut Args);
    fn decode(raw: [u64; 2]) -> Self;
}
impl Value for Entity {
    fn encode(self, a: &mut Args) {
        a.push(self.0);
        a.push(self.1);
    }
    fn decode(raw: [u64; 2]) -> Self {
        Self(raw[0], raw[1])
    }
}
impl Value for Point {
    fn encode(self, a: &mut Args) {
        a.push(u64::from(self.x.to_bits()) | (u64::from(self.y.to_bits()) << 32));
        a.push(u64::from(self.z.to_bits()));
    }
    fn decode(r: [u64; 2]) -> Self {
        Self::new(
            f32::from_bits(r[0] as u32),
            f32::from_bits((r[0] >> 32) as u32),
            f32::from_bits(r[1] as u32),
        )
    }
}
impl Value for i32 {
    fn encode(self, a: &mut Args) {
        a.push(u64::from(self as u32));
    }
    fn decode(r: [u64; 2]) -> Self {
        r[0] as i32
    }
}
impl Value for u32 {
    fn encode(self, a: &mut Args) {
        a.push(u64::from(self));
    }
    fn decode(r: [u64; 2]) -> Self {
        r[0] as u32
    }
}
impl Value for bool {
    fn encode(self, a: &mut Args) {
        a.push(u64::from(self));
    }
    fn decode(r: [u64; 2]) -> Self {
        r[0] as u32 != 0
    }
}
impl Value for f32 {
    fn encode(self, a: &mut Args) {
        a.push(u64::from(self.to_bits()));
    }
    fn decode(r: [u64; 2]) -> Self {
        f32::from_bits(r[0] as u32)
    }
}
impl Value for () {
    fn encode(self, _: &mut Args) {}
    fn decode(_: [u64; 2]) -> Self {}
}

pub(super) trait Game {
    fn invoke(&self, id: Op, args: &Args) -> [u64; 2];
    fn peds(&self, dst: &mut [Entity]) -> usize;
    fn spawn(&self, key: u64, pos: Point, heading: f32) -> bool;
    fn give(&self, player: Entity, key: u32) -> bool;
    fn cash(&self) -> bool;
    fn ground(&self, point: Point) -> Option<f32>;
    // Only the verified story fiber can supply the guest's current roster.
    fn fitness_region(&self) -> Option<super::training::Region> {
        None
    }
    fn fitness_stat(&self, _id: [u32; 4], _set: Option<i32>) -> Option<i32> {
        None
    }
}

macro_rules! bindings {
    ($($op:ident $id:literal $method:ident ($($x:ident: $ty:ty),*) -> $ret:ty;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u64)]
        pub(super) enum Op {
            $($op = $id,)*
            Ground = 0x9CE61954D5D63565,
            StatIdValid = 0xE368BC003B701E68,
            StatIdGetInt = 0x37FD10C1898043D5,
            StatIdSetInt = 0x6A19A1115B220A20,
        }
        impl Op {
            pub const ALL: &[Self] = &[$(Self::$op,)*Self::Ground,
                Self::StatIdValid, Self::StatIdGetInt, Self::StatIdSetInt];
            pub fn results(self) -> usize {
                match self {
                    $(Self::$op => size_of::<$ret>().div_ceil(8),)*
                    Self::Ground | Self::StatIdValid | Self::StatIdGetInt | Self::StatIdSetInt => 1,
                }
            }
        }
        pub(super) trait Calls: Game {
            $(
            #[allow(unused_mut, clippy::too_many_arguments)]
            fn $method(&self, $($x: $ty),*) -> $ret {
                let mut args = Args::default();
                $($x.encode(&mut args);)*
                Value::decode(self.invoke(Op::$op, &args))
            }
            )*
        }
        impl<T: Game> Calls for T {}
    }
}

bindings! {
    GetPlayerIndex 0x26A8372BB81C7A4F get_player_index() -> i32;
    ViPlayerCharacter 0x6BB683FC651CCE47 vi_player_character(index: i32) -> u32;
    CharacterId 0x0CDE8ACB5D22736D character_id(key: u32) -> i32;
    CharacterRank 0x5BEA2E0B99571F5A character_rank(id: i32, field: i32) -> i32;
    SetCharacterRank 0xC9441974E6FA0BD7 set_character_rank(id: i32, field: i32, rank: i32) -> ();
    GetAttributeRank 0xD6FBF21F5B371DC1 get_attribute_rank(player: Entity, field: i32) -> i32;
    SetAttributeBaseRank 0xA2B82B1AA25ED1FD set_attribute_base_rank(player: Entity, field: i32, rank: i32) -> ();
    PlayerPedId 0x6471F11FF69D8A77 player_ped_id() -> Entity;
    DoesEntityExist 0xD1F0E9882BD42914 does_entity_exist(p0: Entity) -> bool;
    IsEntityDead 0x18AFB44582A4E077 is_entity_dead(p0: Entity) -> bool;
    GetEntityCoords 0x6C660BB25792A0F9 get_entity_coords(p0: Entity, p1: bool) -> Point;
    SetEntityCoords 0xF9F5FD94F97BC258 set_entity_coords(p0: Entity, p1: Point, p2: bool, p3: bool, p4: bool, p5: bool, p6: f32) -> ();
    GetOffsetFromEntityInWorldCoords 0x4F1ED7B7E7660CD7 get_offset_from_entity_in_world_coords(p0: Entity, p1: Point) -> Point;
    GetEntityForwardVector 0xA44F6468DBED263F get_entity_forward_vector(p0: Entity) -> Point;
    SetEntityVelocity 0x91692E90E3664484 set_entity_velocity(p0: Entity, p1: Point) -> ();
    GetEntityRotation 0x3CD34B701F635079 get_entity_rotation(p0: Entity, p1: i32) -> Point;
    SetEntityRotation 0x0121BBE16337CEB2 set_entity_rotation(p0: Entity, p1: Point, p2: i32, p3: bool) -> ();
    GetEntitySpeed 0x5ACC207E04945AEF get_entity_speed(p0: Entity) -> f32;
    GetEntityHeading 0x91D0AAF83DCF226A get_entity_heading(p0: Entity) -> f32;
    SetEntityInvincible 0x3BD903475A3C78C9 set_entity_invincible(p0: Entity, p1: bool) -> ();
    SetEntityCanBeDamaged 0x46F179E0F2F92ADD set_entity_can_be_damaged(p0: Entity, p1: bool) -> ();
    GetEntityCanBeDamaged 0x0D0FFA028A20618C get_entity_can_be_damaged(p0: Entity) -> bool;
    IsEntityVisible 0x805BFB3500369134 is_entity_visible(p0: Entity) -> bool;
    SetEntityVisible 0x37B27ED0E86B4B03 set_entity_visible(p0: Entity, p1: bool) -> ();
    GetEntityHealth 0x158C3F087DC97878 get_entity_health(p0: Entity) -> i32;
    GetEntityMaxHealth 0x92E8F3C3EA28A89F get_entity_max_health(p0: Entity, p1: bool) -> i32;
    SetEntityHealth 0x742054EA53D89812 set_entity_health(p0: Entity, p1: i32, p2: Entity, p3: bool, p4: bool) -> ();
    ViGetPedVitalMax 0x9B2B5774602469A3 vi_get_ped_vital_max(p0: Entity, p1: i32) -> f32;
    ViSetPedVital 0xC3357AF4A6E5DEC9 vi_set_ped_vital(p0: Entity, p1: f32, p2: i32) -> ();
    ClearPlayerWantedLevel 0x6D738559B1B46693 clear_player_wanted_level(p0: Entity) -> ();
    SetDisablePlayerWantedLevel 0xC6E004E4798B2EC7 set_disable_player_wanted_level(p0: Entity, p1: bool) -> ();
    GetMaxWantedLevel 0x1D4867B52FB3052E get_max_wanted_level() -> i32;
    SetMaxWantedLevel 0x11DC91E6D75B42D3 set_max_wanted_level(p0: i32) -> ();
    SetPoliceIgnorePlayer 0x3CDC5451252F7504 set_police_ignore_player(p0: Entity, p1: bool) -> ();
    SetEveryoneIgnorePlayer 0x76DA47ADCB9CF589 set_everyone_ignore_player(p0: Entity, p1: bool) -> ();
    GetPlayerWantedLevel 0xF6740262543ACD06 get_player_wanted_level(p0: Entity) -> i32;
    ViRaisePlayerWantedLevel 0x88C97E5E37D82C5F vi_raise_player_wanted_level(p0: Entity, p1: i32) -> ();
    SetPedCanRagdoll 0xA95AB1D54ED7C88F set_ped_can_ragdoll(p0: Entity, p1: bool) -> ();
    RestorePedStamina 0x76405DE098A97F2F restore_ped_stamina(p0: Entity, p1: f32) -> ();
    SetPedMoveRateOverride 0x5AF5C62EF7A407F0 set_ped_move_rate_override(p0: Entity, p1: f32) -> ();
    ViChargeSpecialAbility 0x8C63A2329E25363C vi_charge_special_ability(p0: Entity, p1: i32, p2: f32, p3: bool, p4: bool) -> ();
    ViGetPlayerSpecialAbilityAmount 0xCB46515410D66217 vi_get_player_special_ability_amount(p0: Entity, p1: i32) -> f32;
    SetPedInfiniteAmmoClip 0x494358BE0455E1F9 set_ped_infinite_ammo_clip(p0: Entity, p1: bool) -> ();
    IsPedJumping 0xFF5F4068312543A6 is_ped_jumping(p0: Entity) -> bool;
    GetVehiclePedIsUsing 0xE5D157829F6B52FE get_vehicle_ped_is_using(p0: Entity, p1: bool) -> Entity;
    IsPedRunningMobilePhoneTask 0x7D0DA88AD501AD08 is_ped_running_mobile_phone_task(p0: Entity, p1: bool) -> bool;
    GetVehicleBodyHealth 0x81CC3E91BDEEC47A get_vehicle_body_health(p0: Entity) -> f32;
    GetVehicleEngineHealth 0xBC4DDF7E6F240053 get_vehicle_engine_health(p0: Entity) -> f32;
    GetVehiclePetrolTankHealth 0x92AF6741E1A564CA get_vehicle_petrol_tank_health(p0: Entity) -> f32;
    IsVehicleTyreBurst 0x0522993D57192214 is_vehicle_tyre_burst(p0: Entity, p1: i32, p2: bool) -> bool;
    SetVehicleFixed 0x562E51A9867EED7D set_vehicle_fixed(p0: Entity) -> ();
    SetVehicleEngineHealth 0x74B9AB107423A466 set_vehicle_engine_health(p0: Entity, p1: f32) -> ();
    SetVehicleBodyHealth 0x0D73985FAA33551B set_vehicle_body_health(p0: Entity, p1: f32) -> ();
    SetVehiclePetrolTankHealth 0x1C4136B3954D6E71 set_vehicle_petrol_tank_health(p0: Entity, p1: f32) -> ();
    SetVehicleDirtLevel 0x116EA2F58A73CB9F set_vehicle_dirt_level(p0: Entity, p1: f32) -> ();
    SetVehicleTyreFixed 0xE96DF8FD94B93678 set_vehicle_tyre_fixed(p0: Entity, p1: i32) -> ();
    SetVehicleTyresCanBurst 0xCAEF901A142F5B16 set_vehicle_tyres_can_burst(p0: Entity, p1: bool) -> ();
    SetVehicleCanBeVisiblyDamaged 0x17EEABE3B407ECE5 set_vehicle_can_be_visibly_damaged(p0: Entity, p1: bool) -> ();
    SetVehicleCheatPowerIncrease 0xAD41E5E73182066B set_vehicle_cheat_power_increase(p0: Entity, p1: f32) -> ();
    SetVehicleForwardSpeed 0x60ED09180606D50B set_vehicle_forward_speed(p0: Entity, p1: f32, p2: bool) -> ();
    SetVehicleDoorsShut 0xA4EE0DA55B00329B set_vehicle_doors_shut(p0: Entity, p1: bool) -> ();
    SetVehicleDoorOpen 0x5B98DBEDAAF31C6D set_vehicle_door_open(p0: Entity, p1: i32, p2: bool, p3: bool) -> ();
    SetAllRandomPedsFleeThisFrame 0xD0E214F52A3E6759 set_all_random_peds_flee_this_frame(p0: Entity) -> ();
    SetCreateRandomCops 0xFDB2AC92EFD1974D set_create_random_cops(p0: bool) -> ();
    SetGravityLevel 0x469B4D7149A5CD26 set_gravity_level(p0: i32) -> ();
    SetTimeScale 0xAF7AB7A9697D509F set_time_scale(p0: f32) -> ();
    SetClockTime 0x04D21127C5AD3A60 set_clock_time(p0: i32, p1: i32, p2: i32, p3: bool) -> ();
    PauseClock 0x6D40C881B2E5A6F3 pause_clock(p0: bool, p1: bool) -> ();
    GetClockHours 0x3D4E6E6637D30DF7 get_clock_hours() -> i32;
    GetClockMinutes 0x47DC2440B1E9DDCE get_clock_minutes() -> i32;
    SetWeatherType 0x01F6A4A5A6E8B0E5 set_weather_type(p0: u32, p1: bool, p2: bool, p3: bool, p4: f32, p5: bool, p6: bool) -> ();
    ClearWeatherTypePersist 0xECE1B51627A201A3 clear_weather_type_persist() -> ();
    ForceLightningFlash 0xAEF05F7FC9624A4D force_lightning_flash() -> ();
    GetGameplayCamCoord 0xF467A691A6ACDFDF get_gameplay_cam_coord() -> Point;
    GetGameplayCamRot 0xA7D6A859FDAD2D4A get_gameplay_cam_rot(p0: i32) -> Point;
    GetGameplayCamFov 0x311391AF095691A5 get_gameplay_cam_fov() -> f32;
    IsAimCamActive 0x46F61F889670BA90 is_aim_cam_active() -> bool;
    IsGameplayCamRendering 0xB7CB1BED799F158E is_gameplay_cam_rendering() -> bool;
    IsEntityOnScreen 0x272487E09EC3EA2A is_entity_on_screen(p0: Entity) -> bool;
    HasEntityClearLosToEntity 0xD2DC5E5303200848 has_entity_clear_los_to_entity(p0: Entity, p1: Entity, p2: bool, p3: bool) -> bool;
    IsPedInCombat 0x9959D871B7A60E03 is_ped_in_combat(p0: Entity, p1: Entity) -> bool;
    IsPedAPlayer 0x73934974EDACB3CB is_ped_a_player(p0: Entity) -> bool;
    IsPedHuman 0x566D8862467FF9E2 is_ped_human(p0: Entity) -> bool;
    IsScreenFadedIn 0x0430B50DC8065BD9 is_screen_faded_in() -> bool;
    IsWaypointActive 0x3954A11BDFD4E440 is_waypoint_active() -> bool;
    GetWaypointCoords 0x3C0878C4D64CF2F8 get_waypoint_coords() -> Point;
    HasCollisionLoadedAroundEntity 0xAD4630A3414E9FF6 has_collision_loaded_around_entity(p0: Entity) -> bool;
    RequestCollisionAtCoord 0x9D5FCC36F5C8DF0E request_collision_at_coord(p0: Point) -> ();
    SetTransitionTimecycleModifier 0x0B7E27F3006D85F6 set_transition_timecycle_modifier(p0: i32, p1: f32) -> ();
    ClearTimecycleModifier 0x29CB6E04F1C0B50D clear_timecycle_modifier() -> ();
    GetVehicleTyresCanBurst 0x04A118052839F2CC get_vehicle_tyres_can_burst(p0: Entity) -> bool;
    IsPedOnFoot 0x4C80A64DFE011982 is_ped_on_foot(p0: Entity) -> bool;
    IsPlayerOnline 0xBD224F14ACBC17C1 is_player_online() -> bool;
    IsPlayerSwitchInProgress 0xAD6886E212DF34E0 is_player_switch_in_progress() -> bool;
    IsCinematicCamRendering 0xCE552407408387F8 is_cinematic_cam_rendering() -> bool;
    SetRandomVehicleDensityMultiplierThisFrame 0x6F1E15F3E06E2BBB set_random_vehicle_density_multiplier_this_frame(p0: f32) -> ();
    SetVehicleDensityMultiplierThisFrame 0x03D84ECC9F9C8B14 set_vehicle_density_multiplier_this_frame(p0: f32) -> ();
    SetParkedVehicleDensityMultiplierThisFrame 0xC729E2B501205689 set_parked_vehicle_density_multiplier_this_frame(p0: f32) -> ();
    SetPedDensityMultiplierThisFrame 0x20E10293D13ADD21 set_ped_density_multiplier_this_frame(p0: f32) -> ();
    SetScenarioPedDensityMultiplierThisFrame 0x5E3FC76785AA9EBC set_scenario_ped_density_multiplier_this_frame(p0: f32) -> ();
    SetPedCanBeKnockedOffVehicle 0xE4B883B7859ACA96 set_ped_can_be_knocked_off_vehicle(p0: Entity, p1: i32) -> ();
    InventoryGetInventoryIdFromPed 0x5C09919CEC2DCB5D inventory_get_inventory_id_from_ped(p0: Entity) -> i32;
    InventoryGetInventoryItemCountWithItemid 0x0368842118780FA2 inventory_get_inventory_item_count_with_itemid(p0: i32, p1: u32, p2: bool) -> i32;
    GetTimecycleModifierIndex 0x6C1D4C2C58FAC6BD get_timecycle_modifier_index() -> i32;
}
