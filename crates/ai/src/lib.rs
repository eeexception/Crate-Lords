//! Rule-based AI players for CRATERLORDS.
//!
//! An [`AiPlayer`] looks at the session exactly as any other controller could and
//! answers with ordinary gameplay commands. It cannot touch the game state, pick a
//! different tank, or skip any rule: whatever it asks for is validated by the
//! simulation like a human's input.
//!
//! The decision making is deliberately simple - choose a target, find a firing
//! solution, move if there is none, shoot with some inaccuracy - and lives behind a
//! small interface so other strategies and difficulty levels can be added later.

use craterlords_core::ballistics::{self, Wind};
use craterlords_core::glam::Vec3;
use craterlords_core::prelude::*;
use craterlords_core::session::wrap_angle;

/// A firing solution: how to point the gun so the projectile lands near a target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solution {
    pub yaw: f32,
    pub pitch: f32,
    pub power: f32,
    pub landing: Vec3,
    pub flight_time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Idle,
    /// Waiting a moment before acting so people can follow the game.
    Thinking { left: f32 },
    Moving { goal: Vec3, left: f32, check_pos: Vec3, check_in: f32 },
    /// Gun is laid; waiting briefly, optionally for a tracer to land, before firing.
    Aimed { left: f32, tracer: bool },
    Done,
}

pub struct AiPlayer {
    pub player: PlayerId,
    rng: Rng64,
    step: Step,
    turn: u32,
    moved_this_turn: bool,
    procurement_retry: f32,
    drive_tick: f32,
    idle_time: f32,
}

impl AiPlayer {
    pub fn new(player: PlayerId, seed: u64) -> Self {
        Self {
            player,
            rng: Rng64::new(seed ^ (player.0 as u64 + 1).wrapping_mul(0xA24B_AED4_963E_E407)),
            step: Step::Idle,
            turn: 0,
            moved_this_turn: false,
            procurement_retry: 0.0,
            drive_tick: 0.0,
            idle_time: 0.0,
        }
    }

    /// Called every simulation step. Returns the commands this player wants to issue now.
    pub fn think(&mut self, session: &Session, dt: f32) -> Vec<Command> {
        match session.phase {
            Phase::Procurement => self.procure(session, dt),
            Phase::Battle => self.fight(session, dt),
            _ => Vec::new(),
        }
    }

    // ---------------------------------------------------------------- procurement

    fn procure(&mut self, session: &Session, dt: f32) -> Vec<Command> {
        self.step = Step::Idle;
        self.turn = 0;
        let me = session.player(self.player);
        if me.ready {
            return Vec::new();
        }
        self.procurement_retry -= dt;
        if self.procurement_retry > 0.0 {
            return Vec::new();
        }
        self.procurement_retry = 2.0;
        let cfg = &session.config;
        let mut draft = me.draft;

        // Squad: random classes, always leaving enough money for the remaining slots
        // and a reserve for ammunition and diesel.
        let cheapest = TankClass::ALL.iter().map(|c| cfg.tanks.get(*c).price).min().unwrap_or(0);
        let reserve = (me.budget / 4).min(3000);
        for slot in 0..draft.squad.len() {
            if draft.squad[slot].is_some() {
                continue;
            }
            let open_after = draft.squad.iter().skip(slot + 1).filter(|s| s.is_none()).count() as i64;
            let spent = draft.total_cost(cfg);
            let affordable: Vec<TankClass> = TankClass::ALL
                .iter()
                .copied()
                .filter(|c| spent + cfg.tanks.get(*c).price + open_after * cheapest + reserve <= me.budget)
                .collect();
            let class = if affordable.is_empty() { cheapest_class(cfg) } else { affordable[self.rng.below(affordable.len())] };
            draft.squad[slot] = Some(class);
        }

        // Supplies in order of importance, topping up what is already in stock.
        let wants = [
            (ShopItem::Shell, 24u32, me.inventory.shells),
            (ShopItem::Diesel, 120, me.inventory.diesel as u32),
            (ShopItem::Mortar, 5, me.inventory.mortars),
            (ShopItem::Tracer, 3, me.inventory.tracers),
        ];
        for (item, target, have) in wants {
            let mut q = target.saturating_sub(have);
            while q > 0 {
                draft.set_quantity(item, q);
                if draft.total_cost(cfg) <= me.budget {
                    break;
                }
                q -= 1;
                draft.set_quantity(item, q);
            }
        }

        let mut commands = Vec::new();
        for (slot, class) in draft.squad.iter().enumerate() {
            commands.push(Command::SelectTank { slot: slot as u8, class: *class });
        }
        for item in ShopItem::ALL {
            commands.push(Command::Purchase { item, quantity: draft.quantity(item) });
        }
        commands.push(Command::ConfirmProcurement);
        commands
    }

    // ---------------------------------------------------------------- battle

    fn fight(&mut self, session: &Session, dt: f32) -> Vec<Command> {
        let Some(battle) = session.battle.as_ref() else { return Vec::new() };
        if battle.turn.player != self.player {
            self.step = Step::Idle;
            return Vec::new();
        }
        if battle.turn.number != self.turn {
            self.turn = battle.turn.number;
            self.moved_this_turn = false;
            self.idle_time = 0.0;
            self.step = Step::Thinking { left: session.config.ai.think_delay };
        }
        if battle.turn.phase != TurnPhase::Control {
            return Vec::new();
        }
        let tank = battle.active_tank();
        match self.step {
            Step::Idle | Step::Done => {
                // Still in control although we meant to be finished (a command was
                // refused, say): do not sit out the whole turn timer.
                self.idle_time += dt;
                if self.idle_time > 2.5 {
                    self.idle_time = 0.0;
                    return vec![Command::EndTurn];
                }
                Vec::new()
            }
            Step::Thinking { left } => {
                if left > dt {
                    self.step = Step::Thinking { left: left - dt };
                    return Vec::new();
                }
                self.decide(session, battle, tank)
            }
            Step::Moving { goal, left, check_pos, check_in } => self.drive(session, battle, tank, goal, left - dt, check_pos, check_in - dt, dt),
            Step::Aimed { left, tracer } => {
                if left > dt {
                    self.step = Step::Aimed { left: left - dt, tracer };
                    return Vec::new();
                }
                if tracer {
                    self.step = Step::Aimed { left: 0.5, tracer: false };
                    return vec![Command::FireTracer];
                }
                self.step = Step::Done;
                vec![Command::Fire]
            }
        }
    }

    fn decide(&mut self, session: &Session, battle: &Battle, tank: &TankState) -> Vec<Command> {
        let cfg = &session.config;
        let inv = session.player(self.player).inventory;
        let armed = tank.can_fire() && (inv.shells > 0 || inv.mortars > 0);
        let mobile = tank.mobility(&cfg.rules).can_move && inv.diesel > 1.0 && battle.turn.move_left > 2.0 && !self.moved_this_turn;

        let mut enemies: Vec<&TankState> = battle.tanks.iter().filter(|t| !t.eliminated && t.team != tank.team).collect();
        enemies.sort_by(|a, b| {
            let da = (a.pos - tank.pos).length() * (0.6 + 0.4 * a.total_health_fraction());
            let db = (b.pos - tank.pos).length() * (0.6 + 0.4 * b.total_health_fraction());
            da.total_cmp(&db)
        });
        let Some(nearest) = enemies.first().copied() else {
            self.step = Step::Done;
            return vec![Command::EndTurn];
        };

        if armed {
            let use_mortar = inv.mortars > 0 && (inv.shells == 0 || self.rng.chance(cfg.ai.mortar_chance));
            let weapon = if use_mortar { WeaponKind::Mortar } else { WeaponKind::Shell };
            let blast = cfg.weapons.get(weapon).blast_radius;
            for enemy in &enemies {
                let Some(solution) = solve(session, battle, tank, enemy.pos, weapon) else { continue };
                // Never shoot where the blast would catch our own side.
                let endangers_friend = battle
                    .tanks
                    .iter()
                    .any(|t| !t.eliminated && t.team == tank.team && (t.pos - solution.landing).length() < blast + 2.0);
                if endangers_friend {
                    continue;
                }
                // Now and then take up a better position first.
                if mobile && self.rng.chance(0.25) {
                    if let Some(goal) = self.pick_position(session, battle, tank, nearest.pos, true) {
                        return self.start_moving(goal, tank);
                    }
                }
                return self.lay_gun(session, tank, weapon, solution, inv.tracers > 0);
            }
        }

        // No shot possible from here: close in if we can, otherwise pass.
        if mobile {
            if let Some(goal) = self.pick_position(session, battle, tank, nearest.pos, false) {
                return self.start_moving(goal, tank);
            }
        }
        if armed && !self.moved_this_turn {
            // Stuck and out of options: lob one towards the enemy at full power if it is safe.
            if let Some(cmds) = self.desperate_shot(session, battle, tank, nearest) {
                return cmds;
            }
        }
        self.step = Step::Done;
        vec![Command::EndTurn]
    }

    fn lay_gun(&mut self, session: &Session, tank: &TankState, weapon: WeaponKind, s: Solution, has_tracer: bool) -> Vec<Command> {
        let ai = &session.config.ai;
        let err = ai.aim_error_deg.to_radians();
        let yaw = s.yaw + self.rng.gauss() * err;
        let pitch = s.pitch + self.rng.gauss() * err;
        let power = (s.power * (1.0 + self.rng.gauss() * ai.power_error)).clamp(0.05, 1.0);
        let tracer = has_tracer && weapon == WeaponKind::Shell && self.rng.chance(ai.tracer_chance);
        self.step = Step::Aimed { left: ai.aim_delay, tracer };
        let _ = tank;
        vec![
            Command::Drive { throttle: 0.0, steer: 0.0 },
            Command::SetMode(ControlMode::Aiming),
            Command::SelectWeapon(weapon),
            Command::Aim { yaw, pitch },
            Command::SetPower(power),
        ]
    }

    fn desperate_shot(&mut self, session: &Session, battle: &Battle, tank: &TankState, enemy: &TankState) -> Option<Vec<Command>> {
        let cfg = &session.config;
        let inv = session.player(self.player).inventory;
        let weapon = if inv.shells > 0 { WeaponKind::Shell } else { WeaponKind::Mortar };
        let tcfg = cfg.tanks.get(tank.class);
        let to = enemy.pos - tank.pos;
        let flat = Vec3::new(to.x, 0.0, to.z).normalize_or_zero();
        let elevation = 45.0f32.clamp(tcfg.min_elevation_deg, tcfg.max_elevation_deg).to_radians();
        let dir = (flat * elevation.cos() + Vec3::Y * elevation.sin()).normalize();
        let (yaw, pitch) = tank.aim_for_direction(dir);
        // Predict the landing point and make sure it is not near a friend.
        let mut probe = tank.clone();
        probe.turret_yaw = yaw;
        probe.barrel_pitch = pitch;
        let (muzzle, d) = probe.muzzle(tcfg);
        let accel = projectile_acceleration(cfg, weapon, battle.turn.wind);
        let landing = ballistics::trace_terrain(&battle.world, muzzle, d * tcfg.max_power, accel, session.dt(), 20.0)?.0;
        let blast = cfg.weapons.get(weapon).blast_radius;
        if battle.tanks.iter().any(|t| !t.eliminated && t.team == tank.team && (t.pos - landing).length() < blast + 3.0) {
            return None;
        }
        let s = Solution { yaw, pitch, power: 1.0, landing, flight_time: 0.0 };
        Some(self.lay_gun(session, tank, weapon, s, false))
    }

    // ---------------------------------------------------------------- movement

    fn start_moving(&mut self, goal: Vec3, tank: &TankState) -> Vec<Command> {
        self.moved_this_turn = true;
        self.drive_tick = 0.0;
        self.step = Step::Moving { goal, left: 9.0, check_pos: tank.pos, check_in: 1.5 };
        vec![Command::SetMode(ControlMode::Movement)]
    }

    /// Looks at the ground in eight directions and picks the most useful spot to drive to:
    /// closer to the enemy when out of range, higher ground when repositioning.
    fn pick_position(&mut self, session: &Session, battle: &Battle, tank: &TankState, enemy: Vec3, prefer_height: bool) -> Option<Vec3> {
        let world = &battle.world;
        let size = world.size().as_vec3();
        let reach = battle.turn.move_left.min(14.0);
        if reach < 3.0 {
            return None;
        }
        let ground = |p: Vec3| world.ground_below(p.x.floor() as i32, (p.y + 6.0) as i32, p.z.floor() as i32);
        let here = ground(tank.pos)? as f32;
        let current_dist = (enemy - tank.pos).length();
        let mut best: Option<(f32, Vec3)> = None;
        for i in 0..8 {
            let angle = i as f32 * std::f32::consts::FRAC_PI_4;
            let dir = Vec3::new(angle.cos(), 0.0, angle.sin());
            // Walk the path and give up at cliffs, walls and the map edge.
            let mut last_h = here;
            let mut end = tank.pos;
            let mut d = 2.0;
            while d <= reach {
                let p = tank.pos + dir * d;
                if p.x < 8.0 || p.z < 8.0 || p.x > size.x - 8.0 || p.z > size.z - 8.0 {
                    break;
                }
                let Some(h) = ground(Vec3::new(p.x, last_h, p.z)) else { break };
                let h = h as f32;
                if (h - last_h).abs() > 1.5 {
                    break;
                }
                // Keep clear of other tanks and wrecks.
                if battle.tanks.iter().any(|t| t.id != tank.id && (t.pos - Vec3::new(p.x, t.pos.y, p.z)).length() < 5.0) {
                    break;
                }
                last_h = h;
                end = Vec3::new(p.x, h, p.z);
                d += 2.0;
            }
            let travelled = (end - tank.pos).length();
            if travelled < 4.0 {
                continue;
            }
            let gain = last_h - here;
            let closer = current_dist - (enemy - end).length();
            let score = if prefer_height { gain * 2.0 + closer * 0.1 } else { closer + gain * 0.3 } + self.rng.f32();
            if (prefer_height && gain < 1.0) || (!prefer_height && closer < 1.0) {
                continue;
            }
            if best.map_or(true, |b| score > b.0) {
                best = Some((score, end));
            }
        }
        let _ = session;
        best.map(|b| b.1)
    }

    #[allow(clippy::too_many_arguments)]
    fn drive(&mut self, session: &Session, battle: &Battle, tank: &TankState, goal: Vec3, left: f32, mut check_pos: Vec3, mut check_in: f32, dt: f32) -> Vec<Command> {
        let to = goal - tank.pos;
        let flat = Vec3::new(to.x, 0.0, to.z);
        let inv = session.player(self.player).inventory;
        let mut stop = left <= 0.0 || flat.length() < 2.5 || battle.turn.move_left <= 0.2 || inv.diesel <= 0.5 || battle.turn.time_left < 12.0;
        if check_in <= 0.0 {
            // Not getting anywhere: something is in the way.
            if (tank.pos - check_pos).length() < 0.4 {
                stop = true;
            }
            check_pos = tank.pos;
            check_in = 1.5;
        }
        if stop {
            self.step = Step::Thinking { left: 0.4 };
            return vec![Command::Drive { throttle: 0.0, steer: 0.0 }];
        }
        self.step = Step::Moving { goal, left, check_pos, check_in };
        self.drive_tick -= dt;
        if self.drive_tick > 0.0 {
            return Vec::new();
        }
        self.drive_tick = 0.1;
        let bearing = (-flat.x).atan2(-flat.z);
        let diff = wrap_angle(bearing - tank.yaw());
        let steer = (diff * 2.5).clamp(-1.0, 1.0);
        let throttle = if diff.abs() < 0.5 { 1.0 } else if diff.abs() < 1.2 { 0.4 } else { 0.0 };
        vec![Command::Drive { throttle, steer }]
    }
}

fn cheapest_class(cfg: &GameConfig) -> TankClass {
    *TankClass::ALL.iter().min_by_key(|c| cfg.tanks.get(**c).price).unwrap()
}

fn projectile_acceleration(cfg: &GameConfig, weapon: WeaponKind, wind: Wind) -> Vec3 {
    let (gravity_scale, wind_sens) = cfg.weapons.ballistics(weapon);
    ballistics::acceleration(cfg.rules.gravity, gravity_scale, wind, wind_sens)
}

/// Works out turret yaw, barrel pitch and firing power that land a projectile at
/// `target`, taking gravity, the current wind, the tank's own tilt and its elevation
/// and power limits into account. Returns `None` when the target cannot be reached
/// or terrain is in the way.
pub fn solve(session: &Session, battle: &Battle, tank: &TankState, target: Vec3, weapon: WeaponKind) -> Option<Solution> {
    let cfg = &session.config;
    let tcfg = cfg.tanks.get(tank.class);
    let dt = session.dt();
    let accel = projectile_acceleration(cfg, weapon, battle.turn.wind);
    let (min_pitch, max_pitch) = (tcfg.min_elevation_deg.to_radians(), tcfg.max_elevation_deg.to_radians());
    let mut probe = tank.clone();
    let mut best: Option<Solution> = None;

    // Try flight times from short, flat shots to long, high lobs.
    let mut steps = 24u32;
    while steps <= 780 {
        let n = steps;
        steps += if steps < 180 { 12 } else { 30 };
        // First guess from the gun's pivot, then refine from the real muzzle position.
        let mut origin = tank.sight(tcfg);
        let mut ok = true;
        let mut v0 = Vec3::ZERO;
        for _ in 0..3 {
            v0 = ballistics::launch_velocity(origin, target, accel, n, dt);
            let (yaw, pitch) = tank.aim_for_direction(v0);
            if v0.length() > tcfg.max_power || pitch < min_pitch || pitch > max_pitch {
                ok = false;
                break;
            }
            probe.turret_yaw = yaw;
            probe.barrel_pitch = pitch;
            origin = probe.muzzle(tcfg).0;
        }
        if !ok {
            continue;
        }
        // The barrel direction fixes the launch direction; only speed is free.
        let (muzzle, dir) = probe.muzzle(tcfg);
        let speed = v0.length();
        let velocity = dir * speed;
        let Some((landing, time)) = ballistics::trace_terrain(&battle.world, muzzle, velocity, accel, dt, n as f32 * dt + 1.5) else { continue };
        let miss = (landing - target).length();
        if miss > 3.5 {
            continue; // terrain in the way, or the refinement did not converge
        }
        let s = Solution { yaw: probe.turret_yaw, pitch: probe.barrel_pitch, power: speed / tcfg.max_power, landing, flight_time: time };
        // Prefer the most accurate candidate, with a slight bias towards quicker shots.
        let score = |s: &Solution| (s.landing - target).length() + s.flight_time * 0.05;
        if best.as_ref().map_or(true, |b| score(&s) < score(b)) {
            best = Some(s);
        }
    }
    best
}
