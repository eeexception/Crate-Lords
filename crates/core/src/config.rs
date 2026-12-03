//! All tunable numbers of the game. Nothing in the rules hard-codes balance values:
//! they come from a [`GameConfig`], which can be loaded from `assets/config/game.ron`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TankClass {
    Light,
    Medium,
    Heavy,
    Artillery,
}

impl TankClass {
    pub const ALL: [TankClass; 4] = [TankClass::Light, TankClass::Medium, TankClass::Heavy, TankClass::Artillery];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeaponKind {
    Tracer,
    Shell,
    Mortar,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComponentHp {
    pub hull: f32,
    pub armour: f32,
    pub turret: f32,
    pub barrel: f32,
    pub engine: f32,
    pub track: f32,
    pub ammo: f32,
    pub fuel: f32,
}

impl Default for ComponentHp {
    fn default() -> Self {
        Self { hull: 150.0, armour: 100.0, turret: 80.0, barrel: 40.0, engine: 60.0, track: 55.0, ammo: 45.0, fuel: 40.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TankClassConfig {
    pub name: String,
    pub price: i64,
    /// Kilograms. Heavier tanks are pushed less by explosions.
    pub mass: f32,
    /// Metres per second on flat ground.
    pub move_speed: f32,
    /// Radians per second.
    pub turn_speed: f32,
    /// Metres of powered movement allowed in one turn.
    pub max_move_per_turn: f32,
    /// Litres of diesel per metre of powered movement.
    pub diesel_per_meter: f32,
    /// Fraction of blast damage kept away from protected components while armour is intact.
    pub armour_protection: f32,
    pub hp: ComponentHp,
    pub min_elevation_deg: f32,
    pub max_elevation_deg: f32,
    /// Muzzle velocity in metres per second at 100% firing power.
    pub max_power: f32,
    /// Half extents of the hull box: x = half width, y = half height, z = half length.
    pub hull_half_extents: [f32; 3],
    pub barrel_length: f32,
    /// Distance from the ground to the bottom of the hull (height of the tracks).
    pub ride_height: f32,
}

impl Default for TankClassConfig {
    fn default() -> Self {
        TankConfigs::default().medium
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TankConfigs {
    pub light: TankClassConfig,
    pub medium: TankClassConfig,
    pub heavy: TankClassConfig,
    pub artillery: TankClassConfig,
}

impl TankConfigs {
    pub fn get(&self, class: TankClass) -> &TankClassConfig {
        match class {
            TankClass::Light => &self.light,
            TankClass::Medium => &self.medium,
            TankClass::Heavy => &self.heavy,
            TankClass::Artillery => &self.artillery,
        }
    }
}

impl Default for TankConfigs {
    fn default() -> Self {
        Self {
            light: TankClassConfig {
                name: "Light Tank".into(),
                price: 1200,
                mass: 8000.0,
                move_speed: 7.0,
                turn_speed: 1.6,
                max_move_per_turn: 40.0,
                diesel_per_meter: 0.5,
                armour_protection: 0.25,
                hp: ComponentHp { hull: 100.0, armour: 60.0, turret: 55.0, barrel: 30.0, engine: 45.0, track: 40.0, ammo: 35.0, fuel: 30.0 },
                min_elevation_deg: -8.0,
                max_elevation_deg: 55.0,
                max_power: 24.0,
                hull_half_extents: [1.0, 0.4, 1.6],
                barrel_length: 1.5,
                ride_height: 1.05,
            },
            medium: TankClassConfig {
                name: "Medium Tank".into(),
                price: 1800,
                mass: 14000.0,
                move_speed: 5.0,
                turn_speed: 1.2,
                max_move_per_turn: 28.0,
                diesel_per_meter: 1.0,
                armour_protection: 0.45,
                hp: ComponentHp::default(),
                min_elevation_deg: -6.0,
                max_elevation_deg: 60.0,
                max_power: 31.0,
                hull_half_extents: [1.2, 0.5, 1.9],
                barrel_length: 2.0,
                ride_height: 1.05,
            },
            heavy: TankClassConfig {
                name: "Heavy Tank".into(),
                price: 2600,
                mass: 24000.0,
                move_speed: 3.5,
                turn_speed: 0.9,
                max_move_per_turn: 16.0,
                diesel_per_meter: 2.0,
                armour_protection: 0.65,
                hp: ComponentHp { hull: 220.0, armour: 170.0, turret: 120.0, barrel: 55.0, engine: 80.0, track: 75.0, ammo: 55.0, fuel: 50.0 },
                min_elevation_deg: -5.0,
                max_elevation_deg: 60.0,
                max_power: 37.0,
                hull_half_extents: [1.45, 0.6, 2.3],
                barrel_length: 2.5,
                ride_height: 1.05,
            },
            artillery: TankClassConfig {
                name: "Artillery".into(),
                price: 2400,
                mass: 18000.0,
                move_speed: 2.5,
                turn_speed: 0.7,
                max_move_per_turn: 8.0,
                diesel_per_meter: 3.0,
                armour_protection: 0.35,
                hp: ComponentHp { hull: 130.0, armour: 80.0, turret: 70.0, barrel: 45.0, engine: 55.0, track: 50.0, ammo: 50.0, fuel: 40.0 },
                min_elevation_deg: 15.0,
                max_elevation_deg: 85.0,
                max_power: 48.0,
                hull_half_extents: [1.3, 0.5, 2.1],
                barrel_length: 3.2,
                ride_height: 1.05,
            },
        }
    }
}

/// What a projectile does when it touches something solid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CollisionResponse {
    /// Explodes (or, for a non-destructive projectile, simply stops) on first contact.
    Explode,
    /// Bounces and rolls, then explodes when the fuse runs out.
    Bounce { restitution: f32, friction: f32, fuse: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeaponConfig {
    pub name: String,
    pub price: i64,
    /// Radius in which tank components take damage.
    pub blast_radius: f32,
    /// Damage at the centre of the blast, falling off linearly to the edge.
    pub blast_damage: f32,
    /// Extra damage to the component the projectile physically hit.
    pub direct_damage: f32,
    /// Radius in which terrain is damaged.
    pub crater_radius: f32,
    /// Terrain damage at the centre; compared against material durability.
    pub terrain_power: f32,
    /// Impulse (kg*m/s) applied to bodies at the centre of the blast.
    pub impulse: f32,
    /// Horizontal acceleration per unit of wind strength.
    pub wind_sensitivity: f32,
    pub gravity_scale: f32,
    pub projectile_radius: f32,
    pub response: CollisionResponse,
    pub destructive: bool,
    pub ends_turn: bool,
    /// Seconds after which a projectile that never hit anything is removed.
    pub max_lifetime: f32,
}

impl Default for WeaponConfig {
    fn default() -> Self {
        WeaponsConfig::default().shell
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeaponsConfig {
    pub tracer: WeaponConfig,
    pub shell: WeaponConfig,
    pub mortar: WeaponConfig,
}

impl WeaponsConfig {
    pub fn get(&self, kind: WeaponKind) -> &WeaponConfig {
        match kind {
            WeaponKind::Tracer => &self.tracer,
            WeaponKind::Shell => &self.shell,
            WeaponKind::Mortar => &self.mortar,
        }
    }

    /// Ballistic parameters `(gravity_scale, wind_sensitivity)`. The tracer always
    /// borrows the standard shell's values so both fly the same path.
    pub fn ballistics(&self, kind: WeaponKind) -> (f32, f32) {
        let w = match kind {
            WeaponKind::Tracer | WeaponKind::Shell => &self.shell,
            WeaponKind::Mortar => &self.mortar,
        };
        (w.gravity_scale, w.wind_sensitivity)
    }
}

impl Default for WeaponsConfig {
    fn default() -> Self {
        let shell = WeaponConfig {
            name: "Standard Shell".into(),
            price: 80,
            blast_radius: 4.5,
            blast_damage: 50.0,
            direct_damage: 35.0,
            crater_radius: 3.6,
            terrain_power: 4.0,
            impulse: 60000.0,
            wind_sensitivity: 0.15,
            gravity_scale: 1.0,
            projectile_radius: 0.15,
            response: CollisionResponse::Explode,
            destructive: true,
            ends_turn: true,
            max_lifetime: 30.0,
        };
        let tracer = WeaponConfig {
            name: "Tracer".into(),
            price: 20,
            blast_radius: 0.0,
            blast_damage: 0.0,
            direct_damage: 0.0,
            crater_radius: 0.0,
            terrain_power: 0.0,
            impulse: 0.0,
            destructive: false,
            ends_turn: false,
            ..shell.clone()
        };
        let mortar = WeaponConfig {
            name: "Mortar".into(),
            price: 150,
            blast_radius: 5.5,
            blast_damage: 55.0,
            direct_damage: 0.0,
            crater_radius: 4.2,
            terrain_power: 4.5,
            impulse: 75000.0,
            wind_sensitivity: 0.12,
            gravity_scale: 1.0,
            projectile_radius: 0.3,
            response: CollisionResponse::Bounce { restitution: 0.45, friction: 0.25, fuse: 5.0 },
            destructive: true,
            ends_turn: true,
            max_lifetime: 30.0,
        };
        Self { tracer, shell, mortar }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldGenConfig {
    /// World size in chunks of 16 voxels.
    pub chunks_x: i32,
    pub chunks_y: i32,
    pub chunks_z: i32,
    /// Average ground level in voxels.
    pub base_height: f32,
    pub hill_amplitude: f32,
    pub mountain_amplitude: f32,
    pub valley_depth: f32,
    /// Horizontal size of large terrain features in voxels.
    pub feature_scale: f32,
    /// 0 = smooth, 1 = many terraces and cliffs.
    pub cliff_strength: f32,
    pub canyon_depth: f32,
    pub canyon_width: f32,
    /// 0 = no caves, 1 = many.
    pub cave_density: f32,
    /// Vertical reach of overhanging terrain in voxels.
    pub overhang_amplitude: f32,
    /// Distance kept between spawn points and the map edge.
    pub spawn_margin: i32,
    pub spawn_pad_radius: i32,
}

impl Default for WorldGenConfig {
    fn default() -> Self {
        Self {
            chunks_x: 8,
            chunks_y: 4,
            chunks_z: 8,
            base_height: 18.0,
            hill_amplitude: 7.0,
            mountain_amplitude: 24.0,
            valley_depth: 6.0,
            feature_scale: 56.0,
            cliff_strength: 0.5,
            canyon_depth: 9.0,
            canyon_width: 0.035,
            cave_density: 0.5,
            overhang_amplitude: 5.0,
            spawn_margin: 12,
            spawn_pad_radius: 4,
        }
    }
}

/// Explosion strength a voxel of each material withstands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerrainConfig {
    pub grass_durability: f32,
    pub dirt_durability: f32,
    pub sand_durability: f32,
    pub stone_durability: f32,
    pub bedrock_durability: f32,
}

impl Default for TerrainConfig {
    fn default() -> Self {
        Self { grass_durability: 1.0, dirt_durability: 1.0, sand_durability: 0.6, stone_durability: 2.4, bedrock_durability: 40.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EliminationRule {
    /// Out when the hull is destroyed, the ammunition detonates, or the tank can neither move nor fire.
    HullAmmoOrHelpless,
    /// Out as soon as it cannot fire (or is wrecked).
    CannotFire,
    /// Out only when wrecked (hull destroyed or ammunition detonated).
    HullOrAmmoOnly,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlastConfig {
    pub radius: f32,
    pub damage: f32,
    pub crater_radius: f32,
    pub terrain_power: f32,
    pub impulse: f32,
}

impl Default for BlastConfig {
    fn default() -> Self {
        Self { radius: 6.5, damage: 110.0, crater_radius: 4.5, terrain_power: 5.0, impulse: 90000.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RulesConfig {
    pub gravity: f32,
    /// Simulation steps per second.
    pub tick_rate: u32,
    pub turn_time: f32,
    pub tracer_pauses_timer: bool,
    /// Longest time the game waits for the world to settle after an attack.
    pub resolve_timeout: f32,
    pub resolve_min_time: f32,
    /// How long everything must stay still before the next turn starts.
    pub settle_time: f32,
    pub settle_linear_speed: f32,
    pub settle_angular_speed: f32,
    pub elimination: EliminationRule,
    pub friendly_fire: bool,
    pub self_damage: bool,
    pub wind_max: f32,
    /// Chance of a turn with no wind at all.
    pub calm_chance: f32,
    /// Turns without any damage after which the battle is decided on surviving tanks.
    pub stalemate_turns: u32,
    pub fire_chance: f32,
    pub fire_turns: u8,
    pub fire_damage: f32,
    /// Sudden speed loss (m/s) above which a tank takes impact damage.
    pub impact_speed_threshold: f32,
    pub impact_damage_per_speed: f32,
    pub ammo_explosion: BlastConfig,
    /// One-track or damaged-engine speed multipliers.
    pub one_track_speed_factor: f32,
    pub fuel_tank_loss_disables_movement: bool,
    pub max_debris: usize,
    /// Tanks below this height have fallen out of the world.
    pub kill_height: f32,
}

impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            gravity: 9.81,
            tick_rate: 60,
            turn_time: 45.0,
            tracer_pauses_timer: true,
            resolve_timeout: 12.0,
            resolve_min_time: 1.5,
            settle_time: 0.7,
            settle_linear_speed: 0.4,
            settle_angular_speed: 0.6,
            elimination: EliminationRule::HullAmmoOrHelpless,
            friendly_fire: true,
            self_damage: true,
            wind_max: 10.0,
            calm_chance: 0.1,
            stalemate_turns: 64,
            fire_chance: 0.5,
            fire_turns: 8,
            fire_damage: 4.0,
            impact_speed_threshold: 9.0,
            impact_damage_per_speed: 6.0,
            ammo_explosion: BlastConfig::default(),
            one_track_speed_factor: 0.4,
            fuel_tank_loss_disables_movement: true,
            max_debris: 24,
            kill_height: -12.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SquadPersistence {
    /// Every round each player buys a new squad of four.
    Fresh,
    /// Surviving tanks stay in the squad for free; only losses are bought again.
    KeepSurvivors,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EconomyConfig {
    pub initial_budget: i64,
    pub diesel_price: i64,
    pub keep_budget: bool,
    pub keep_inventory: bool,
    pub squad_persistence: SquadPersistence,
    /// Budgets are topped up to this before each procurement so nobody is unable to field a squad.
    pub min_round_budget: i64,
    pub reward_participation: i64,
    pub reward_win: i64,
    pub reward_per_damage: f32,
    pub reward_per_component: i64,
    pub reward_per_elimination: i64,
    pub reward_per_critical: i64,
    pub reward_per_surviving_tank: i64,
    pub penalty_per_friendly_damage: f32,
    pub default_rounds: u32,
}

impl Default for EconomyConfig {
    fn default() -> Self {
        Self {
            initial_budget: 12000,
            diesel_price: 2,
            keep_budget: true,
            keep_inventory: true,
            squad_persistence: SquadPersistence::Fresh,
            min_round_budget: 8000,
            reward_participation: 2500,
            reward_win: 3000,
            reward_per_damage: 2.0,
            reward_per_component: 60,
            reward_per_elimination: 500,
            reward_per_critical: 250,
            reward_per_surviving_tank: 300,
            penalty_per_friendly_damage: 2.0,
            default_rounds: 3,
        }
    }
}

/// Tuning of the tank suspension and drive forces used by the physics host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhysicsConfig {
    /// How far the suspension sags under the tank's own weight, in metres.
    pub suspension_sag: f32,
    /// Damping ratio of the suspension (1 = critically damped).
    pub suspension_damping: f32,
    /// Extra reach of the suspension below its rest length.
    pub suspension_droop: f32,
    pub track_friction: f32,
    /// How quickly tracks reach their target speed (1/s).
    pub drive_response: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub debris_lifetime_bodies: usize,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            suspension_sag: 0.12,
            suspension_damping: 0.9,
            suspension_droop: 0.35,
            track_friction: 1.3,
            drive_response: 6.0,
            linear_damping: 0.05,
            angular_damping: 0.6,
            debris_lifetime_bodies: 24,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    /// Standard deviation of the aiming error in degrees.
    pub aim_error_deg: f32,
    /// Standard deviation of the firing power error as a fraction.
    pub power_error: f32,
    /// Seconds an AI player waits before acting, so humans can follow what happens.
    pub think_delay: f32,
    /// Seconds an AI player keeps the gun laid on target before firing.
    pub aim_delay: f32,
    pub mortar_chance: f32,
    pub tracer_chance: f32,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self { aim_error_deg: 1.6, power_error: 0.035, think_delay: 0.9, aim_delay: 1.0, mortar_chance: 0.25, tracer_chance: 0.2 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameConfig {
    pub rules: RulesConfig,
    pub tanks: TankConfigs,
    pub weapons: WeaponsConfig,
    pub world: WorldGenConfig,
    pub terrain: TerrainConfig,
    pub economy: EconomyConfig,
    pub physics: PhysicsConfig,
    pub ai: AiConfig,
}

impl GameConfig {
    pub fn from_ron(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    pub fn to_ron(&self) -> String {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).unwrap_or_default()
    }

    /// Loads the configuration from a file, falling back to defaults when it is missing or invalid.
    pub fn load_or_default(path: &std::path::Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match Self::from_ron(&text) {
                Ok(cfg) => (cfg, None),
                Err(e) => (Self::default(), Some(format!("{}: {e}; using defaults", path.display()))),
            },
            Err(_) => (Self::default(), None),
        }
    }
}
