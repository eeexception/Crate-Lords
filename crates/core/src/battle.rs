//! One battle: the voxel world, the tanks, projectiles, explosions, component damage
//! and the turn lifecycle. Rigid-body motion is supplied by the host through
//! [`Battle::apply_physics`]; everything else is decided here.

use crate::ballistics::{self, Contact, ProjectileState, Wind};
use crate::command::ControlMode;
use crate::config::{CollisionResponse, GameConfig, WeaponKind};
use crate::economy::PlayerState;
use crate::event::{GameEvent, HitTarget};
use crate::ids::{DebrisId, PlayerId, ProjectileId, TankId, TeamId, TANKS_PER_PLAYER};
use crate::rng::Rng64;
use crate::session::{BattleFormat, Winner};
use crate::tank::{rest_height, ComponentKind, Obb, TankState};
use crate::turn::{generate_queue, tank_id, TurnPhase, TurnState};
use crate::voxel::VoxelWorld;
use crate::worldgen;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Combat achievements of one player in one battle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerStats {
    pub shots: u32,
    pub damage_dealt: f32,
    pub friendly_damage: f32,
    pub components_destroyed: u32,
    pub eliminations: u32,
    pub criticals: u32,
}

/// A component that broke off a tank and now lies around as a physical obstacle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DebrisState {
    pub id: DebrisId,
    pub tank: TankId,
    pub component: ComponentKind,
    pub pos: Vec3,
    pub rot: Quat,
    pub half: Vec3,
    pub lin_vel: Vec3,
    pub ang_vel: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BodyRef {
    Tank(TankId),
    Debris(DebrisId),
}

/// Rigid-body state reported back by the physics host after each step.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BodyUpdate {
    pub body: BodyRef,
    pub pos: Vec3,
    pub rot: Quat,
    pub lin_vel: Vec3,
    pub ang_vel: Vec3,
    /// At least one track touches the ground.
    pub grounded: bool,
}

/// Something the rules want the physics host to do to a body.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PhysicsRequest {
    Impulse { body: BodyRef, impulse: Vec3, point: Vec3 },
}

/// What the tracks of a tank should currently try to do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DriveCommand {
    /// Target speed along the hull's forward axis, m/s.
    pub forward_speed: f32,
    /// Target turning rate, rad/s, positive to the left.
    pub yaw_rate: f32,
    /// Tracks grip the ground (hold position when no speed is requested).
    pub brake: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Blast {
    center: Vec3,
    radius: f32,
    damage: f32,
    crater_radius: f32,
    terrain_power: f32,
    impulse: f32,
    source: Option<PlayerId>,
    direct: Option<(TankId, ComponentKind, f32)>,
    secondary: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Battle {
    pub seed: u64,
    pub format: BattleFormat,
    pub world: VoxelWorld,
    pub tanks: Vec<TankState>,
    /// The fixed global turn queue. Generated once, never reordered.
    pub queue: Vec<TankId>,
    pub turn: TurnState,
    pub projectiles: Vec<ProjectileState>,
    pub debris: Vec<DebrisState>,
    pub outcome: Option<Winner>,
    /// Indexed by player.
    pub stats: Vec<PlayerStats>,
    pub turns_since_damage: u32,
    next_projectile: u32,
    next_debris: u32,
    moved_accum: f32,
    rng: Rng64,
    #[serde(skip)]
    physics_requests: Vec<PhysicsRequest>,
    #[serde(skip)]
    pending_blasts: Vec<Blast>,
}

/// Borrowed pieces of the session a battle needs while it runs.
pub struct Ctx<'a> {
    pub cfg: &'a GameConfig,
    pub players: &'a mut Vec<PlayerState>,
    pub events: &'a mut Vec<GameEvent>,
}

impl Battle {
    /// Generates the battlefield, places every tank and builds the turn queue.
    pub fn new(ctx: &mut Ctx, seed: u64, format: BattleFormat, world_cfg: &crate::config::WorldGenConfig, round: u32) -> Battle {
        let mut rng = Rng64::new(seed ^ 0xC8A7_E810_8D5C_0FFE);
        let mut world = worldgen::generate(seed, world_cfg);
        let count = ctx.players.len() * TANKS_PER_PLAYER;
        let mut spawns = worldgen::place_spawns(&mut world, count, world_cfg, &mut rng);
        rng.shuffle(&mut spawns);

        let mut tanks = Vec::with_capacity(count);
        for player in ctx.players.iter() {
            for slot in 0..TANKS_PER_PLAYER {
                let class = player.squad[slot];
                let tcfg = ctx.cfg.tanks.get(class);
                let id = tank_id(player.id, slot);
                let spawn = spawns[id.index()];
                let pos = spawn.ground + Vec3::Y * (rest_height(tcfg) + 0.05);
                tanks.push(TankState::new(id, player.id, player.team, class, slot as u8, tcfg, pos, spawn.yaw));
            }
        }
        let ids: Vec<(PlayerId, TeamId)> = ctx.players.iter().map(|p| (p.id, p.team)).collect();
        let queue = generate_queue(format, &ids, &mut rng);
        let first = queue[0];
        let mut battle = Battle {
            seed,
            format,
            world,
            turn: TurnState {
                number: 0,
                queue_pos: 0,
                tank: first,
                player: tanks[first.index()].owner,
                time_left: 0.0,
                move_left: 0.0,
                wind: Wind::default(),
                phase: TurnPhase::Control,
                mode: ControlMode::Movement,
                attacked: false,
            },
            tanks,
            queue,
            projectiles: Vec::new(),
            debris: Vec::new(),
            outcome: None,
            stats: vec![PlayerStats::default(); ctx.players.len()],
            turns_since_damage: 0,
            next_projectile: 0,
            next_debris: 0,
            moved_accum: 0.0,
            rng,
            physics_requests: Vec::new(),
            pending_blasts: Vec::new(),
        };
        ctx.events.push(GameEvent::BattleStarted { round, seed });
        battle.begin_turn(ctx, 0);
        battle
    }

    pub fn tank(&self, id: TankId) -> &TankState {
        &self.tanks[id.index()]
    }

    pub fn active_tank(&self) -> &TankState {
        &self.tanks[self.turn.tank.index()]
    }

    pub fn take_physics_requests(&mut self) -> Vec<PhysicsRequest> {
        std::mem::take(&mut self.physics_requests)
    }

    /// Tanks of a player that are still in the fight.
    pub fn remaining_tanks(&self, player: PlayerId) -> usize {
        self.tanks.iter().filter(|t| t.owner == player && !t.eliminated).count()
    }

    /// The next `count` tanks that will get a turn after the current one.
    pub fn upcoming(&self, count: usize) -> Vec<TankId> {
        let n = self.queue.len();
        (1..=n)
            .map(|o| self.queue[(self.turn.queue_pos + o) % n])
            .filter(|id| !self.tank(*id).eliminated)
            .take(count)
            .collect()
    }

    // ---------------------------------------------------------------- turns

    fn generate_wind(&mut self, cfg: &GameConfig) -> Wind {
        let direction = self.rng.range(0.0, std::f32::consts::TAU);
        let calm = self.rng.chance(cfg.rules.calm_chance);
        let strength = self.rng.range(0.0, cfg.rules.wind_max);
        Wind { direction, strength: if calm { 0.0 } else { strength } }
    }

    /// Starts the turn of the first eligible tank at or after `from` in the queue.
    fn begin_turn(&mut self, ctx: &mut Ctx, from: usize) {
        // Burning tanks suffer at the start of every turn.
        if self.turn.number > 0 {
            for i in 0..self.tanks.len() {
                if self.tanks[i].burning_turns > 0 {
                    self.tanks[i].burning_turns -= 1;
                    let id = self.tanks[i].id;
                    self.damage_component(ctx, id, ComponentKind::Hull, ctx.cfg.rules.fire_damage, None);
                    self.damage_component(ctx, id, ComponentKind::Engine, ctx.cfg.rules.fire_damage, None);
                }
            }
            self.flush_blasts(ctx);
            self.check_victory();
            if self.outcome.is_some() {
                return;
            }
        }
        let n = self.queue.len();
        let Some(pos) = (0..n).map(|o| (from + o) % n).find(|p| !self.tank(self.queue[*p]).eliminated) else {
            self.outcome = Some(Winner::Draw);
            return;
        };
        for t in &mut self.tanks {
            t.drive = Default::default();
        }
        let id = self.queue[pos];
        let wind = self.generate_wind(ctx.cfg);
        let tank = &self.tanks[id.index()];
        self.turn = TurnState {
            number: self.turn.number + 1,
            queue_pos: pos,
            tank: id,
            player: tank.owner,
            time_left: ctx.cfg.rules.turn_time,
            move_left: ctx.cfg.tanks.get(tank.class).max_move_per_turn,
            wind,
            phase: TurnPhase::Control,
            mode: ControlMode::Movement,
            attacked: false,
        };
        self.moved_accum = 0.0;
        ctx.events.push(GameEvent::TurnStarted { turn: self.turn.number, tank: id, player: tank.owner });
        ctx.events.push(GameEvent::WindChanged { wind });
    }

    /// Ends the control phase; the turn itself ends once the world has settled.
    pub(crate) fn end_control(&mut self, cfg: &GameConfig, attacked: bool) {
        let t = self.turn.tank.index();
        self.tanks[t].drive = Default::default();
        self.turn.attacked = attacked;
        // Without an attack there is nothing to watch, so skip the minimum viewing time.
        let elapsed = if attacked { 0.0 } else { cfg.rules.resolve_min_time };
        self.turn.phase = TurnPhase::Resolving { elapsed, quiet: 0.0 };
    }

    fn finish_turn(&mut self, ctx: &mut Ctx) {
        self.flush_moved(ctx);
        ctx.events.push(GameEvent::TurnCompleted { turn: self.turn.number, tank: self.turn.tank, attacked: self.turn.attacked });
        self.turns_since_damage += 1;
        self.check_victory();
        // Nobody can hurt anybody any more: decide the battle on surviving tanks.
        let out_of_ammo = ctx.players.iter().all(|p| p.inventory.shells == 0 && p.inventory.mortars == 0 || self.remaining_tanks(p.id) == 0);
        let disarmed = self.tanks.iter().all(|t| t.eliminated || !t.can_fire());
        if self.outcome.is_none() && (self.turns_since_damage >= ctx.cfg.rules.stalemate_turns || out_of_ammo || disarmed) {
            self.outcome = Some(self.winner_by_survivors());
        }
        if self.outcome.is_none() {
            self.begin_turn(ctx, self.turn.queue_pos + 1);
        }
    }

    fn flush_moved(&mut self, ctx: &mut Ctx) {
        if self.moved_accum > 0.01 {
            let t = self.active_tank();
            ctx.events.push(GameEvent::TankMoved { tank: t.id, position: t.pos, distance: self.moved_accum });
            self.moved_accum = 0.0;
        }
    }

    fn winner_for_team(&self, team: TeamId) -> Winner {
        match self.format {
            BattleFormat::TeamBattle => Winner::Team(team),
            _ => self.tanks.iter().find(|t| t.team == team).map(|t| Winner::Player(t.owner)).unwrap_or(Winner::Draw),
        }
    }

    fn teams_alive(&self) -> Vec<(TeamId, usize)> {
        let mut teams: Vec<(TeamId, usize)> = Vec::new();
        for t in self.tanks.iter().filter(|t| !t.eliminated) {
            match teams.iter_mut().find(|(id, _)| *id == t.team) {
                Some((_, n)) => *n += 1,
                None => teams.push((t.team, 1)),
            }
        }
        teams
    }

    /// The battle is over when at most one side still has tanks in the fight.
    fn check_victory(&mut self) {
        if self.outcome.is_some() {
            return;
        }
        let teams = self.teams_alive();
        match teams.len() {
            0 => self.outcome = Some(Winner::Draw),
            1 => self.outcome = Some(self.winner_for_team(teams[0].0)),
            _ => {}
        }
    }

    fn winner_by_survivors(&self) -> Winner {
        let teams = self.teams_alive();
        let best = teams.iter().map(|t| t.1).max().unwrap_or(0);
        let leaders: Vec<_> = teams.iter().filter(|t| t.1 == best).collect();
        if leaders.len() == 1 {
            self.winner_for_team(leaders[0].0)
        } else {
            Winner::Draw
        }
    }

    // ---------------------------------------------------------------- driving

    /// What the physics host should make a tank's tracks do this step.
    pub fn drive_command(&self, cfg: &GameConfig, players: &[PlayerState], id: TankId) -> DriveCommand {
        let t = self.tank(id);
        if t.wreck {
            return DriveCommand { forward_speed: 0.0, yaw_rate: 0.0, brake: false };
        }
        let mut cmd = DriveCommand { forward_speed: 0.0, yaw_rate: 0.0, brake: true };
        if id == self.turn.tank && self.turn.phase == TurnPhase::Control && self.turn.mode == ControlMode::Movement {
            let mob = t.mobility(&cfg.rules);
            let diesel = players[t.owner.index()].inventory.diesel;
            if mob.can_move && diesel > 0.0 {
                let tcfg = cfg.tanks.get(t.class);
                if self.turn.move_left > 0.0 {
                    cmd.forward_speed = t.drive.throttle * tcfg.move_speed * mob.speed_factor;
                }
                cmd.yaw_rate = t.drive.steer * tcfg.turn_speed * mob.turn_factor;
            }
        }
        cmd
    }

    // ---------------------------------------------------------------- firing

    /// Launches a projectile from the active tank. Validation happens in the session.
    pub(crate) fn fire(&mut self, ctx: &mut Ctx, weapon: WeaponKind) {
        let t = self.active_tank();
        let tcfg = ctx.cfg.tanks.get(t.class);
        let (muzzle, dir) = t.muzzle(tcfg);
        let vel = dir * (t.power.clamp(0.0, 1.0) * tcfg.max_power);
        let (tank, owner) = (t.id, t.owner);
        let id = ProjectileId(self.next_projectile);
        self.next_projectile += 1;
        self.projectiles.push(ProjectileState { id, weapon, owner_tank: tank, owner_player: owner, pos: muzzle, vel, age: 0.0, bounces: 0, resting: false });
        self.stats[owner.index()].shots += 1;
        ctx.events.push(GameEvent::WeaponFired { tank, weapon, position: muzzle, direction: dir });
        ctx.events.push(GameEvent::ProjectileSpawned { id, weapon, position: muzzle, velocity: vel });
        if ctx.cfg.weapons.get(weapon).ends_turn {
            self.flush_moved(ctx);
            self.end_control(ctx.cfg, true);
        } else {
            let t = self.turn.tank.index();
            self.tanks[t].drive = Default::default();
            self.turn.phase = TurnPhase::TracerFlight;
        }
    }

    // ---------------------------------------------------------------- stepping

    /// Advances timers and projectiles by one fixed step. Call before the physics step.
    pub fn step(&mut self, ctx: &mut Ctx, dt: f32) {
        if self.outcome.is_some() {
            return;
        }
        if self.turn.phase == TurnPhase::Control {
            self.turn.time_left -= dt;
            if self.turn.time_left <= 0.0 {
                self.turn.time_left = 0.0;
                self.flush_moved(ctx);
                self.end_control(ctx.cfg, false);
            }
        } else if self.turn.phase == TurnPhase::TracerFlight && !ctx.cfg.rules.tracer_pauses_timer {
            self.turn.time_left = (self.turn.time_left - dt).max(0.0);
        }
        self.step_projectiles(ctx, dt);
        self.flush_blasts(ctx);
    }

    /// The first thing a projectile touches along a segment.
    fn first_contact(&self, cfg: &GameConfig, origin: Vec3, dir: Vec3, len: f32, radius: f32, ignore: Option<TankId>) -> Option<(Contact, HitTarget)> {
        let mut best: Option<(Contact, HitTarget)> = None;
        if let Some(hit) = self.world.raycast(origin, dir, len) {
            best = Some((Contact { t: hit.t, point: origin + dir * hit.t, normal: hit.normal.as_vec3() }, HitTarget::Terrain));
        }
        let consider = |t: f32, normal: Vec3, target: HitTarget, best: &mut Option<(Contact, HitTarget)>| {
            if best.as_ref().map_or(true, |b| t < b.0.t) {
                *best = Some((Contact { t, point: origin + dir * t, normal }, target));
            }
        };
        for tank in &self.tanks {
            if Some(tank.id) == ignore || (tank.pos - origin).length() > len + 8.0 {
                continue;
            }
            let tcfg = cfg.tanks.get(tank.class);
            for kind in [
                ComponentKind::Hull,
                ComponentKind::Armour,
                ComponentKind::Turret,
                ComponentKind::Barrel,
                ComponentKind::LeftTrack,
                ComponentKind::RightTrack,
            ] {
                // A destroyed hull is still a wreck you can hit; other destroyed parts are gone.
                if kind != ComponentKind::Hull && !tank.alive(kind) {
                    continue;
                }
                if let Some((t, normal)) = tank.world_obb(tcfg, kind).ray(origin, dir, len, radius) {
                    consider(t, normal, HitTarget::Tank { tank: tank.id, component: kind }, &mut best);
                }
            }
        }
        for d in &self.debris {
            if (d.pos - origin).length() > len + 6.0 {
                continue;
            }
            if let Some((t, normal)) = (Obb { center: d.pos, rot: d.rot, half: d.half }).ray(origin, dir, len, radius) {
                consider(t, normal, HitTarget::Debris, &mut best);
            }
        }
        best
    }

    fn step_projectiles(&mut self, ctx: &mut Ctx, dt: f32) {
        if self.projectiles.is_empty() {
            return;
        }
        let size = self.world.size().as_vec3();
        let projectiles = std::mem::take(&mut self.projectiles);
        let mut kept = Vec::with_capacity(projectiles.len());
        for mut p in projectiles {
            let wcfg = ctx.cfg.weapons.get(p.weapon);
            let (gravity_scale, wind_sens) = ctx.cfg.weapons.ballistics(p.weapon);
            let accel = ballistics::acceleration(ctx.cfg.rules.gravity, gravity_scale, self.turn.wind, wind_sens);
            p.age += dt;

            if let CollisionResponse::Bounce { fuse, .. } = wcfg.response {
                if p.age >= fuse {
                    self.impact(ctx, &p, p.pos, HitTarget::Timer);
                    continue;
                }
            }
            if p.age > wcfg.max_lifetime {
                ctx.events.push(GameEvent::ProjectileExpired { id: p.id });
                continue;
            }
            if p.resting {
                // Stay put while something solid is underneath; fall again if it is blown away.
                if self.world.is_solid_at(p.pos - Vec3::Y * 0.2) {
                    kept.push(p);
                    continue;
                }
                p.resting = false;
            }

            let (new_pos, new_vel) = ballistics::integrate(p.pos, p.vel, accel, dt);
            let seg = new_pos - p.pos;
            let len = seg.length();
            let dir = if len > 1e-6 { seg / len } else { Vec3::NEG_Y };
            let ignore = if p.age < 0.3 { Some(p.owner_tank) } else { None };
            match self.first_contact(ctx.cfg, p.pos, dir, len, wcfg.projectile_radius, ignore) {
                None => {
                    p.pos = new_pos;
                    p.vel = new_vel;
                    let margin = 96.0;
                    if p.pos.y < ctx.cfg.rules.kill_height || p.pos.x < -margin || p.pos.z < -margin || p.pos.x > size.x + margin || p.pos.z > size.z + margin {
                        ctx.events.push(GameEvent::ProjectileExpired { id: p.id });
                        continue;
                    }
                    kept.push(p);
                }
                Some((contact, target)) => match wcfg.response {
                    CollisionResponse::Explode => {
                        self.impact(ctx, &p, contact.point, target);
                    }
                    CollisionResponse::Bounce { .. } => {
                        let impact_speed = -new_vel.dot(contact.normal);
                        let mut v = ballistics::bounce(new_vel, contact.normal, wcfg.response);
                        if v.dot(contact.normal).abs() < 1e-3 {
                            // Rolling: lose a little speed every step.
                            v *= (1.0 - 1.5 * dt).max(0.0);
                        }
                        p.pos = contact.point + contact.normal * 0.02;
                        p.vel = v;
                        if impact_speed > 2.5 {
                            p.bounces += 1;
                            ctx.events.push(GameEvent::ProjectileBounced { id: p.id, position: p.pos, speed: impact_speed });
                        }
                        if contact.normal.y > 0.7 && v.length() < 0.6 {
                            p.vel = Vec3::ZERO;
                            p.resting = true;
                        }
                        kept.push(p);
                    }
                },
            }
        }
        // Blasts may have been queued above; projectiles spawned meanwhile (none today) are kept too.
        kept.append(&mut self.projectiles);
        self.projectiles = kept;
    }

    fn impact(&mut self, ctx: &mut Ctx, p: &ProjectileState, point: Vec3, target: HitTarget) {
        let wcfg = ctx.cfg.weapons.get(p.weapon);
        ctx.events.push(GameEvent::ProjectileImpacted { id: p.id, weapon: p.weapon, position: point, target });
        if !wcfg.destructive {
            return;
        }
        let direct = match target {
            HitTarget::Tank { tank, component } if wcfg.direct_damage > 0.0 => Some((tank, component, wcfg.direct_damage)),
            _ => None,
        };
        self.pending_blasts.push(Blast {
            center: point,
            radius: wcfg.blast_radius,
            damage: wcfg.blast_damage,
            crater_radius: wcfg.crater_radius,
            terrain_power: wcfg.terrain_power,
            impulse: wcfg.impulse,
            source: Some(p.owner_player),
            direct,
            secondary: false,
        });
    }

    // ---------------------------------------------------------------- damage

    /// Detonates an explosion directly. Used by tests and future scripted weapons.
    pub fn detonate(&mut self, ctx: &mut Ctx, center: Vec3, weapon: WeaponKind, source: Option<PlayerId>) {
        let w = ctx.cfg.weapons.get(weapon);
        self.pending_blasts.push(Blast {
            center,
            radius: w.blast_radius,
            damage: w.blast_damage,
            crater_radius: w.crater_radius,
            terrain_power: w.terrain_power,
            impulse: w.impulse,
            source,
            direct: None,
            secondary: false,
        });
        self.flush_blasts(ctx);
    }

    fn flush_blasts(&mut self, ctx: &mut Ctx) {
        while let Some(b) = self.pending_blasts.pop() {
            self.apply_blast(ctx, b);
        }
    }

    fn apply_blast(&mut self, ctx: &mut Ctx, b: Blast) {
        ctx.events.push(GameEvent::ExplosionOccurred { position: b.center, radius: b.radius, secondary: b.secondary });
        let removed = self.world.explode(b.center, b.crater_radius, b.terrain_power, &ctx.cfg.terrain);
        if removed > 0 {
            ctx.events.push(GameEvent::TerrainModified { center: b.center, radius: b.crater_radius, removed });
        }
        if let Some((tank, component, amount)) = b.direct {
            let target = if component == ComponentKind::Hull && self.tank(tank).alive(ComponentKind::Armour) { ComponentKind::Armour } else { component };
            if self.damage_allowed(ctx.cfg, tank, b.source) {
                self.damage_component(ctx, tank, target, amount, b.source);
            }
        }
        for i in 0..self.tanks.len() {
            let tank = &self.tanks[i];
            let id = tank.id;
            let tcfg = ctx.cfg.tanks.get(tank.class);
            let hull = tank.world_obb(tcfg, ComponentKind::Hull);
            let hull_point = hull.closest_point(b.center);
            let hull_dist = (hull_point - b.center).length();
            if hull_dist > b.radius * 1.3 + 4.0 {
                continue;
            }
            // Push the tank away from the blast.
            let reach = b.radius * 1.3;
            if b.impulse > 0.0 && hull_dist < reach {
                let away = (tank.pos + Vec3::Y * 0.3 - b.center).normalize_or_zero();
                let dir = (away + Vec3::Y * 0.35).normalize_or_zero();
                let strength = b.impulse * (1.0 - hull_dist / reach);
                self.physics_requests.push(PhysicsRequest::Impulse { body: BodyRef::Tank(id), impulse: dir * strength, point: hull_point });
            }
            if b.damage <= 0.0 || !self.damage_allowed(ctx.cfg, id, b.source) {
                continue;
            }
            let armoured = tank.alive(ComponentKind::Armour);
            let mut hits: Vec<(ComponentKind, f32)> = Vec::new();
            for kind in ComponentKind::ALL {
                if !tank.alive(kind) {
                    continue;
                }
                let d = tank.world_obb(tcfg, kind).distance(b.center);
                if d >= b.radius {
                    continue;
                }
                let mut dmg = b.damage * (1.0 - d / b.radius);
                if kind.is_protected() && armoured {
                    dmg *= 1.0 - tcfg.armour_protection.clamp(0.0, 1.0);
                }
                hits.push((kind, dmg));
            }
            for (kind, dmg) in hits {
                self.damage_component(ctx, id, kind, dmg, b.source);
            }
        }
        if b.impulse > 0.0 {
            for d in &self.debris {
                let dist = (d.pos - b.center).length();
                let reach = b.radius * 1.3;
                if dist < reach {
                    let dir = ((d.pos - b.center).normalize_or_zero() + Vec3::Y * 0.5).normalize_or_zero();
                    let impulse = dir * b.impulse * 0.02 * (1.0 - dist / reach);
                    self.physics_requests.push(PhysicsRequest::Impulse { body: BodyRef::Debris(d.id), impulse, point: d.pos });
                }
            }
        }
    }

    fn damage_allowed(&self, cfg: &GameConfig, target: TankId, source: Option<PlayerId>) -> bool {
        let Some(source) = source else { return true };
        let t = self.tank(target);
        if t.owner == source {
            return cfg.rules.self_damage;
        }
        let source_team = self.tanks.iter().find(|x| x.owner == source).map(|x| x.team);
        if source_team == Some(t.team) {
            return cfg.rules.friendly_fire;
        }
        true
    }

    /// Applies damage to one component and works out everything that follows from it.
    pub fn damage_component(&mut self, ctx: &mut Ctx, id: TankId, kind: ComponentKind, amount: f32, source: Option<PlayerId>) {
        let ti = id.index();
        if amount <= 0.0 || self.tanks[ti].components[kind.index()].destroyed {
            return;
        }
        let was_eliminated = self.tanks[ti].eliminated;
        let (owner, team) = (self.tanks[ti].owner, self.tanks[ti].team);
        let comp = &mut self.tanks[ti].components[kind.index()];
        let dealt = amount.min(comp.hp);
        comp.hp -= dealt;
        let remaining = comp.hp;
        let destroyed = remaining <= 0.001;
        ctx.events.push(GameEvent::ComponentDamaged { tank: id, component: kind, amount: dealt, remaining });

        // Credit (or blame) the player responsible. Shooting wrecks earns nothing.
        let hostile_source = source.filter(|s| ctx.players[s.index()].team != team);
        if !was_eliminated {
            self.turns_since_damage = 0;
            if let Some(s) = source {
                if hostile_source.is_some() {
                    self.stats[s.index()].damage_dealt += dealt;
                } else {
                    // Own tanks and team-mates both count as friendly fire.
                    self.stats[s.index()].friendly_damage += dealt;
                }
            }
        }
        if !destroyed {
            return;
        }
        self.tanks[ti].components[kind.index()].destroyed = true;
        self.tanks[ti].components[kind.index()].hp = 0.0;
        ctx.events.push(GameEvent::ComponentDestroyed { tank: id, component: kind, critical: kind.is_critical() });
        if !was_eliminated {
            if let Some(s) = hostile_source {
                self.stats[s.index()].components_destroyed += 1;
                if kind.is_critical() {
                    self.stats[s.index()].criticals += 1;
                }
            }
        }
        if kind.detaches() {
            self.spawn_debris(ctx, id, kind);
        }
        match kind {
            ComponentKind::Turret => {
                // The barrel is mounted on the turret and goes with it.
                if self.tanks[ti].alive(ComponentKind::Barrel) {
                    let c = &mut self.tanks[ti].components[ComponentKind::Barrel.index()];
                    c.destroyed = true;
                    c.hp = 0.0;
                    ctx.events.push(GameEvent::ComponentDestroyed { tank: id, component: ComponentKind::Barrel, critical: false });
                }
            }
            ComponentKind::Hull => self.tanks[ti].wreck = true,
            ComponentKind::Ammo => {
                self.tanks[ti].wreck = true;
                let tank = &self.tanks[ti];
                let center = tank.world_obb(ctx.cfg.tanks.get(tank.class), ComponentKind::Ammo).center;
                let a = &ctx.cfg.rules.ammo_explosion;
                self.pending_blasts.push(Blast {
                    center,
                    radius: a.radius,
                    damage: a.damage,
                    crater_radius: a.crater_radius,
                    terrain_power: a.terrain_power,
                    impulse: a.impulse,
                    source,
                    direct: None,
                    secondary: true,
                });
            }
            ComponentKind::Fuel => {
                // The tank's share of the player's diesel drains away.
                let sharing = self.tanks.iter().filter(|t| t.owner == owner && !t.wreck).count().max(1) as f32;
                let inv = &mut ctx.players[owner.index()].inventory;
                inv.diesel -= inv.diesel / sharing;
                if self.rng.chance(ctx.cfg.rules.fire_chance) {
                    self.tanks[ti].burning_turns = ctx.cfg.rules.fire_turns;
                    ctx.events.push(GameEvent::TankIgnited { tank: id });
                }
            }
            _ => {}
        }
        self.update_elimination(ctx, id, source);
    }

    fn update_elimination(&mut self, ctx: &mut Ctx, id: TankId, source: Option<PlayerId>) {
        let ti = id.index();
        if self.tanks[ti].eliminated || !self.tanks[ti].should_be_eliminated(&ctx.cfg.rules) {
            return;
        }
        self.tanks[ti].eliminated = true;
        self.tanks[ti].drive = Default::default();
        let team = self.tanks[ti].team;
        let by = source.filter(|s| ctx.players[s.index()].team != team);
        if let Some(s) = by {
            self.stats[s.index()].eliminations += 1;
        }
        ctx.events.push(GameEvent::TankEliminated { tank: id, by, wrecked: self.tanks[ti].wreck });
    }

    fn spawn_debris(&mut self, ctx: &mut Ctx, id: TankId, kind: ComponentKind) {
        let tank = &self.tanks[id.index()];
        let tcfg = ctx.cfg.tanks.get(tank.class);
        let mut obb = tank.world_obb(tcfg, kind);
        if kind == ComponentKind::Armour {
            // Armour comes off as a plate rather than a hull-sized box.
            obb.half = Vec3::new(obb.half.x * 0.8, 0.08, obb.half.z * 0.6);
            obb.center += tank.up() * (tcfg.hull_half_extents[1] + 0.3);
        }
        let outward = (obb.center - tank.pos).normalize_or_zero();
        let jitter = Vec3::new(self.rng.range(-1.0, 1.0), self.rng.range(0.0, 1.0), self.rng.range(-1.0, 1.0));
        let debris = DebrisState {
            id: DebrisId(self.next_debris),
            tank: id,
            component: kind,
            pos: obb.center + outward * 0.15,
            rot: obb.rot,
            half: obb.half,
            lin_vel: tank.lin_vel + outward * 3.0 + Vec3::Y * 4.5 + jitter * 1.5,
            ang_vel: jitter * 4.0,
        };
        self.next_debris += 1;
        ctx.events.push(GameEvent::DebrisSpawned { id: debris.id, tank: id, component: kind });
        self.debris.push(debris);
        // Keep the number of loose physical objects bounded: the oldest pieces vanish.
        let max = ctx.cfg.rules.max_debris.max(1);
        if self.debris.len() > max {
            let excess = self.debris.len() - max;
            self.debris.drain(0..excess);
        }
    }

    // ---------------------------------------------------------------- physics feedback

    /// Takes the rigid-body state after the physics step: tank motion is paid for in
    /// diesel and movement allowance, hard impacts cause damage, and the turn advances
    /// once everything has come to rest.
    pub fn apply_physics(&mut self, ctx: &mut Ctx, dt: f32, updates: &[BodyUpdate]) {
        if self.outcome.is_some() {
            return;
        }
        for u in updates {
            match u.body {
                BodyRef::Debris(id) => {
                    if let Some(d) = self.debris.iter_mut().find(|d| d.id == id) {
                        d.pos = u.pos;
                        d.rot = u.rot;
                        d.lin_vel = u.lin_vel;
                        d.ang_vel = u.ang_vel;
                    }
                }
                BodyRef::Tank(id) => self.apply_tank_update(ctx, dt, id, u),
            }
        }
        self.flush_blasts(ctx);

        match self.turn.phase {
            TurnPhase::Control => {
                if self.active_tank().eliminated {
                    self.end_control(ctx.cfg, false);
                }
            }
            TurnPhase::TracerFlight => {
                if self.projectiles.is_empty() {
                    self.turn.phase = TurnPhase::Control;
                }
            }
            TurnPhase::Resolving { elapsed, quiet } => {
                let r = &ctx.cfg.rules;
                let elapsed = elapsed + dt;
                let moving = self.tanks.iter().any(|t| t.pos.y > r.kill_height && (t.lin_vel.length() > r.settle_linear_speed || t.ang_vel.length() > r.settle_angular_speed))
                    || self.debris.iter().any(|d| d.pos.y > r.kill_height && d.lin_vel.length() > r.settle_linear_speed * 2.0);
                let busy = moving || !self.projectiles.is_empty() || !self.pending_blasts.is_empty();
                let quiet = if busy { 0.0 } else { quiet + dt };
                self.turn.phase = TurnPhase::Resolving { elapsed, quiet };
                let settled = elapsed >= r.resolve_min_time && quiet >= r.settle_time;
                let timed_out = elapsed >= r.resolve_timeout && self.projectiles.is_empty();
                if settled || timed_out {
                    self.finish_turn(ctx);
                }
            }
        }
    }

    fn apply_tank_update(&mut self, ctx: &mut Ctx, dt: f32, id: TankId, u: &BodyUpdate) {
        let ti = id.index();
        let rules = &ctx.cfg.rules;
        let (old_pos, old_yaw, old_speed, forward) = {
            let t = &self.tanks[ti];
            (t.pos, t.yaw(), t.lin_vel.length(), t.forward())
        };
        {
            let t = &mut self.tanks[ti];
            t.pos = u.pos;
            t.rot = u.rot;
            t.lin_vel = u.lin_vel;
            t.ang_vel = u.ang_vel;
            t.grounded = u.grounded;
        }
        let t = &self.tanks[ti];
        let tcfg = ctx.cfg.tanks.get(t.class);

        // Only powered movement of the active tank costs diesel and movement allowance.
        // Being thrown, falling or sliding is free.
        if id == self.turn.tank && self.turn.phase == TurnPhase::Control && u.grounded && !t.eliminated {
            let drive = t.drive;
            let owner = t.owner.index();
            let mut dist = 0.0;
            if drive.throttle != 0.0 {
                dist = (u.pos - old_pos).dot(forward).abs().min(tcfg.move_speed * dt * 1.5).min(self.turn.move_left.max(0.0));
            }
            let mut arc = 0.0;
            if drive.steer != 0.0 {
                let mut dyaw = t.yaw() - old_yaw;
                if dyaw > std::f32::consts::PI {
                    dyaw -= std::f32::consts::TAU;
                } else if dyaw < -std::f32::consts::PI {
                    dyaw += std::f32::consts::TAU;
                }
                arc = dyaw.abs().min(tcfg.turn_speed * dt * 1.5) * tcfg.hull_half_extents[0] * 0.5;
            }
            if dist > 0.0 || arc > 0.0 {
                let inv = &mut ctx.players[owner].inventory;
                inv.diesel = (inv.diesel - (dist + arc) * tcfg.diesel_per_meter).max(0.0);
                self.turn.move_left = (self.turn.move_left - dist).max(0.0);
                self.moved_accum += dist;
                let out_of_diesel = inv.diesel <= 0.0;
                if out_of_diesel {
                    self.tanks[ti].drive = Default::default();
                } else if self.turn.move_left <= 0.0 {
                    self.tanks[ti].drive.throttle = 0.0;
                }
                if self.moved_accum >= 2.0 {
                    self.flush_moved(ctx);
                }
            }
        }

        // Hard landings and collisions damage the running gear and hull.
        let lost = old_speed - u.lin_vel.length();
        if lost > rules.impact_speed_threshold {
            let dmg = (lost - rules.impact_speed_threshold) * rules.impact_damage_per_speed;
            self.damage_component(ctx, id, ComponentKind::LeftTrack, dmg * 0.5, None);
            self.damage_component(ctx, id, ComponentKind::RightTrack, dmg * 0.5, None);
            let target = if self.tanks[ti].alive(ComponentKind::Armour) { ComponentKind::Armour } else { ComponentKind::Hull };
            self.damage_component(ctx, id, target, dmg, None);
        }

        // Fallen out of the world.
        if u.pos.y < rules.kill_height && !self.tanks[ti].eliminated {
            self.tanks[ti].wreck = true;
            self.update_elimination(ctx, id, None);
        }
    }

    /// Body updates describing the current state with everything at rest. Lets tests and
    /// tools advance a battle without a physics engine.
    pub fn static_updates(&self) -> Vec<BodyUpdate> {
        self.tanks
            .iter()
            .map(|t| BodyUpdate { body: BodyRef::Tank(t.id), pos: t.pos, rot: t.rot, lin_vel: Vec3::ZERO, ang_vel: Vec3::ZERO, grounded: true })
            .chain(self.debris.iter().map(|d| BodyUpdate { body: BodyRef::Debris(d.id), pos: d.pos, rot: d.rot, lin_vel: Vec3::ZERO, ang_vel: Vec3::ZERO, grounded: true }))
            .collect()
    }
}
