//! The game session: players, procurement, consecutive battle rounds, results and
//! rewards. It validates every command against the authoritative state.

use crate::battle::{Battle, BodyUpdate, Ctx, PhysicsRequest, PlayerStats};
use crate::command::{Command, ControlMode, Reject};
use crate::config::{GameConfig, SquadPersistence, WeaponKind, WorldGenConfig};
use crate::economy::{Inventory, PlayerState, ProcurementDraft};
use crate::event::GameEvent;
use crate::ids::{PlayerId, TankId, TeamId, TANKS_PER_PLAYER};
use crate::tank::ComponentKind;
use crate::turn::TurnPhase;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BattleFormat {
    /// Two players, each on their own.
    Duel,
    /// Four players in two teams of two.
    TeamBattle,
    /// Four players, everyone against everyone.
    FreeForAll,
}

impl BattleFormat {
    pub const ALL: [BattleFormat; 3] = [BattleFormat::Duel, BattleFormat::TeamBattle, BattleFormat::FreeForAll];

    pub fn player_count(self) -> usize {
        match self {
            BattleFormat::Duel => 2,
            BattleFormat::TeamBattle | BattleFormat::FreeForAll => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BattleFormat::Duel => "Duel",
            BattleFormat::TeamBattle => "Team Battle",
            BattleFormat::FreeForAll => "Free for All",
        }
    }

    /// Team of the player in the given seat. Outside team battles everyone is their own team.
    pub fn team_of(self, seat: usize) -> TeamId {
        match self {
            BattleFormat::TeamBattle => TeamId((seat / 2) as u8),
            _ => TeamId(seat as u8),
        }
    }
}

/// How a session is set up and who may join. Battle formats are independent of this.
/// Modes only configure the session; they all run the same simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameMode {
    /// Local session with any mix of human (hot seat) and AI players.
    Skirmish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControllerKind {
    Human,
    Ai,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerSetup {
    pub name: String,
    pub controller: ControllerKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionSetup {
    pub format: BattleFormat,
    pub mode: GameMode,
    pub players: Vec<PlayerSetup>,
    pub seed: u64,
    pub rounds: u32,
    pub world: WorldGenConfig,
}

impl SessionSetup {
    /// One human against AI opponents (and an AI team-mate in a team battle).
    pub fn single_player(format: BattleFormat, seed: u64, cfg: &GameConfig) -> Self {
        let players = (0..format.player_count())
            .map(|i| PlayerSetup {
                name: if i == 0 { "Player".to_string() } else { format!("CPU {i}") },
                controller: if i == 0 { ControllerKind::Human } else { ControllerKind::Ai },
            })
            .collect();
        Self { format, mode: GameMode::Skirmish, players, seed, rounds: cfg.economy.default_rounds, world: cfg.world.clone() }
    }

    /// Every seat controlled by the same kind of controller.
    pub fn uniform(format: BattleFormat, controller: ControllerKind, seed: u64, cfg: &GameConfig) -> Self {
        let mut s = Self::single_player(format, seed, cfg);
        for (i, p) in s.players.iter_mut().enumerate() {
            p.controller = controller;
            p.name = format!("{} {}", if controller == ControllerKind::Ai { "CPU" } else { "Player" }, i + 1);
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Winner {
    Player(PlayerId),
    Team(TeamId),
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Procurement,
    Battle,
    Results,
    SessionOver,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerResult {
    pub player: PlayerId,
    pub won: bool,
    pub surviving: Vec<TankId>,
    pub destroyed: Vec<TankId>,
    pub stats: PlayerStats,
    pub reward: i64,
    pub budget: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BattleResults {
    pub round: u32,
    pub winner: Winner,
    pub players: Vec<PlayerResult>,
    pub final_round: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub config: GameConfig,
    pub setup: SessionSetup,
    pub phase: Phase,
    /// Current round, starting at 1.
    pub round: u32,
    pub players: Vec<PlayerState>,
    pub battle: Option<Battle>,
    pub results: Option<BattleResults>,
    /// Simulation steps since the session started.
    pub tick: u64,
    #[serde(skip)]
    events: Vec<GameEvent>,
}

impl Session {
    pub fn new(config: GameConfig, setup: SessionSetup) -> Result<Session, String> {
        if setup.players.len() != setup.format.player_count() {
            return Err(format!("{} needs exactly {} players, got {}", setup.format.label(), setup.format.player_count(), setup.players.len()));
        }
        if setup.rounds == 0 {
            return Err("a session needs at least one round".into());
        }
        let players = setup
            .players
            .iter()
            .enumerate()
            .map(|(i, p)| PlayerState {
                id: PlayerId(i as u8),
                name: p.name.clone(),
                team: setup.format.team_of(i),
                controller: p.controller,
                budget: config.economy.initial_budget,
                inventory: Inventory::default(),
                draft: ProcurementDraft::default(),
                ready: false,
                squad: Vec::new(),
                rounds_won: 0,
            })
            .collect();
        let mut s = Session { config, setup, phase: Phase::Procurement, round: 1, players, battle: None, results: None, tick: 0, events: Vec::new() };
        s.events.push(GameEvent::RoundPrepared { round: 1 });
        Ok(s)
    }

    pub fn drain_events(&mut self) -> Vec<GameEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn player(&self, id: PlayerId) -> &PlayerState {
        &self.players[id.index()]
    }

    pub fn dt(&self) -> f32 {
        1.0 / self.config.rules.tick_rate.max(1) as f32
    }

    /// The player whose tank is active, during a battle.
    pub fn active_player(&self) -> Option<PlayerId> {
        match (&self.battle, self.phase) {
            (Some(b), Phase::Battle) => Some(b.turn.player),
            _ => None,
        }
    }

    pub fn are_hostile(&self, a: PlayerId, b: PlayerId) -> bool {
        self.players[a.index()].team != self.players[b.index()].team
    }

    pub fn take_physics_requests(&mut self) -> Vec<PhysicsRequest> {
        self.battle.as_mut().map(|b| b.take_physics_requests()).unwrap_or_default()
    }

    // ---------------------------------------------------------------- commands

    /// Validates a command against the authoritative state and, if valid, applies it.
    pub fn submit(&mut self, player: PlayerId, command: Command) -> Result<(), Reject> {
        if player.index() >= self.players.len() {
            return Err(Reject::UnknownPlayer);
        }
        match command {
            Command::SelectTank { .. } | Command::Purchase { .. } | Command::ConfirmProcurement => self.procurement_command(player, command),
            Command::NextRound => {
                if self.phase != Phase::Results {
                    return Err(Reject::WrongPhase);
                }
                self.next_round();
                Ok(())
            }
            _ => self.battle_command(player, command),
        }
    }

    fn procurement_command(&mut self, player: PlayerId, command: Command) -> Result<(), Reject> {
        if self.phase != Phase::Procurement {
            return Err(Reject::WrongPhase);
        }
        let cfg = &self.config;
        let p = &mut self.players[player.index()];
        if p.ready {
            return Err(Reject::AlreadyConfirmed);
        }
        match command {
            Command::SelectTank { slot, class } => {
                if slot as usize >= TANKS_PER_PLAYER {
                    return Err(Reject::InvalidSlot);
                }
                let mut draft = p.draft;
                draft.squad[slot as usize] = class;
                if draft.total_cost(cfg) > p.budget {
                    return Err(Reject::InsufficientBudget);
                }
                p.draft = draft;
            }
            Command::Purchase { item, quantity } => {
                if quantity > 100_000 {
                    return Err(Reject::InvalidValue);
                }
                let mut draft = p.draft;
                draft.set_quantity(item, quantity);
                if draft.total_cost(cfg) > p.budget {
                    return Err(Reject::InsufficientBudget);
                }
                p.draft = draft;
            }
            Command::ConfirmProcurement => {
                if !p.draft.squad_complete() {
                    return Err(Reject::SquadIncomplete);
                }
                let cost = p.draft.total_cost(cfg);
                if cost > p.budget {
                    return Err(Reject::InsufficientBudget);
                }
                p.budget -= cost;
                p.inventory.diesel += p.draft.diesel as f32;
                p.inventory.tracers += p.draft.tracers;
                p.inventory.shells += p.draft.shells;
                p.inventory.mortars += p.draft.mortars;
                p.squad = p.draft.squad.iter().map(|c| c.unwrap()).collect();
                p.ready = true;
                self.events.push(GameEvent::ProcurementConfirmed { player });
                if self.players.iter().all(|p| p.ready) {
                    self.start_battle();
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn battle_command(&mut self, player: PlayerId, command: Command) -> Result<(), Reject> {
        if self.phase != Phase::Battle {
            return Err(Reject::WrongPhase);
        }
        let Session { config, players, battle, events, .. } = self;
        let battle = battle.as_mut().ok_or(Reject::WrongPhase)?;
        if battle.turn.player != player {
            return Err(Reject::NotYourTurn);
        }
        if battle.turn.phase != TurnPhase::Control {
            return Err(Reject::NotControllable);
        }
        let id = battle.turn.tank;
        let ti = id.index();
        let class = battle.tanks[ti].class;
        let tcfg = config.tanks.get(class);
        let inventory = players[player.index()].inventory;
        match command {
            Command::Drive { throttle, steer } => {
                if !throttle.is_finite() || !steer.is_finite() {
                    return Err(Reject::InvalidValue);
                }
                let (throttle, steer) = (throttle.clamp(-1.0, 1.0), steer.clamp(-1.0, 1.0));
                if throttle != 0.0 || steer != 0.0 {
                    if battle.turn.mode != ControlMode::Movement {
                        return Err(Reject::WrongMode);
                    }
                    if !battle.tanks[ti].mobility(&config.rules).can_move {
                        return Err(Reject::Immobilised);
                    }
                    if inventory.diesel <= 0.0 {
                        return Err(Reject::NoDiesel);
                    }
                    if throttle != 0.0 && steer == 0.0 && battle.turn.move_left <= 0.0 {
                        return Err(Reject::MovementAllowanceSpent);
                    }
                }
                battle.tanks[ti].drive = crate::tank::DriveInput { throttle, steer };
            }
            Command::SelectWeapon(kind) => {
                if kind == WeaponKind::Tracer {
                    return Err(Reject::WeaponNotSelectable);
                }
                battle.tanks[ti].weapon = kind;
            }
            Command::Aim { yaw, pitch } => {
                if !yaw.is_finite() || !pitch.is_finite() {
                    return Err(Reject::InvalidValue);
                }
                if !battle.tanks[ti].alive(ComponentKind::Turret) {
                    return Err(Reject::CannotFire);
                }
                let t = &mut battle.tanks[ti];
                t.turret_yaw = wrap_angle(yaw);
                t.barrel_pitch = pitch.clamp(tcfg.min_elevation_deg.to_radians(), tcfg.max_elevation_deg.to_radians());
            }
            Command::SetPower(power) => {
                if !power.is_finite() {
                    return Err(Reject::InvalidValue);
                }
                battle.tanks[ti].power = power.clamp(0.02, 1.0);
            }
            Command::SetMode(mode) => {
                battle.turn.mode = mode;
                if mode == ControlMode::Aiming {
                    battle.tanks[ti].drive = Default::default();
                }
            }
            Command::FireTracer | Command::Fire => {
                let weapon = if command == Command::FireTracer { WeaponKind::Tracer } else { battle.tanks[ti].weapon };
                if !battle.tanks[ti].can_fire() {
                    return Err(Reject::CannotFire);
                }
                if inventory.ammo(weapon) == 0 {
                    return Err(Reject::NoAmmunition);
                }
                *players[player.index()].inventory.ammo_mut(weapon) -= 1;
                let mut ctx = Ctx { cfg: config, players, events };
                battle.fire(&mut ctx, weapon);
            }
            Command::EndTurn => battle.end_control(config, false),
            _ => unreachable!(),
        }
        Ok(())
    }

    /// Runs a closure with direct access to the battle. This is the hook for scripted
    /// events (story missions) and tests; ordinary play goes through [`Session::submit`].
    pub fn with_battle<R>(&mut self, f: impl FnOnce(&mut Battle, &mut Ctx) -> R) -> Option<R> {
        let Session { config, players, battle, events, .. } = self;
        let battle = battle.as_mut()?;
        let r = f(battle, &mut Ctx { cfg: config, players, events });
        if battle.outcome.is_some() && self.phase == Phase::Battle {
            self.finish_battle();
        }
        Some(r)
    }

    // ---------------------------------------------------------------- lifecycle

    fn round_seed(&self) -> u64 {
        self.setup.seed.wrapping_add((self.round as u64 - 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn start_battle(&mut self) {
        let seed = self.round_seed();
        let world_cfg = self.setup.world.clone();
        let Session { config, players, events, .. } = self;
        let mut ctx = Ctx { cfg: config, players, events };
        let battle = Battle::new(&mut ctx, seed, self.setup.format, &world_cfg, self.round);
        self.battle = Some(battle);
        self.results = None;
        self.phase = Phase::Battle;
    }

    /// Advances timers, projectiles and explosions by one fixed step.
    pub fn step(&mut self, dt: f32) {
        self.tick += 1;
        if self.phase != Phase::Battle {
            return;
        }
        let Session { config, players, battle, events, .. } = self;
        if let Some(battle) = battle.as_mut() {
            battle.step(&mut Ctx { cfg: config, players, events }, dt);
        }
    }

    /// Feeds the rigid-body state back after the physics step.
    pub fn apply_physics(&mut self, dt: f32, updates: &[BodyUpdate]) {
        if self.phase != Phase::Battle {
            return;
        }
        let Session { config, players, battle, events, .. } = self;
        let Some(battle) = battle.as_mut() else { return };
        battle.apply_physics(&mut Ctx { cfg: config, players, events }, dt, updates);
        if battle.outcome.is_some() {
            self.finish_battle();
        }
    }

    /// One full simulation step with every body held still. For tests and tools that
    /// run the rules without a physics engine.
    pub fn step_static(&mut self, dt: f32) {
        self.step(dt);
        let updates = self.battle.as_ref().map(|b| b.static_updates()).unwrap_or_default();
        self.take_physics_requests();
        self.apply_physics(dt, &updates);
    }

    fn finish_battle(&mut self) {
        let Some(battle) = self.battle.as_ref() else { return };
        let winner = battle.outcome.unwrap_or(Winner::Draw);
        let eco = &self.config.economy;
        let mut results = Vec::new();
        for p in &mut self.players {
            let won = match winner {
                Winner::Player(id) => id == p.id,
                Winner::Team(team) => team == p.team,
                Winner::Draw => false,
            };
            let stats = battle.stats[p.id.index()];
            let surviving: Vec<TankId> = battle.tanks.iter().filter(|t| t.owner == p.id && !t.eliminated).map(|t| t.id).collect();
            let destroyed: Vec<TankId> = battle.tanks.iter().filter(|t| t.owner == p.id && t.eliminated).map(|t| t.id).collect();
            let mut reward = eco.reward_participation
                + (stats.damage_dealt * eco.reward_per_damage) as i64
                + stats.components_destroyed as i64 * eco.reward_per_component
                + stats.eliminations as i64 * eco.reward_per_elimination
                + stats.criticals as i64 * eco.reward_per_critical
                + surviving.len() as i64 * eco.reward_per_surviving_tank
                - (stats.friendly_damage * eco.penalty_per_friendly_damage) as i64;
            if won {
                reward += eco.reward_win;
                p.rounds_won += 1;
            }
            let reward = reward.max(0);
            p.budget += reward;
            results.push(PlayerResult { player: p.id, won, surviving, destroyed, stats, reward, budget: p.budget });
        }
        self.events.push(GameEvent::BattleCompleted { winner });
        self.events.push(GameEvent::RewardsDistributed { rewards: results.iter().map(|r| (r.player, r.reward)).collect() });
        self.results = Some(BattleResults { round: self.round, winner, players: results, final_round: self.round >= self.setup.rounds });
        self.phase = Phase::Results;
    }

    fn next_round(&mut self) {
        if self.round >= self.setup.rounds {
            self.phase = Phase::SessionOver;
            self.events.push(GameEvent::SessionCompleted);
            return;
        }
        let eco = self.config.economy.clone();
        for p in &mut self.players {
            let mut draft = ProcurementDraft::default();
            if eco.squad_persistence == SquadPersistence::KeepSurvivors {
                if let Some(b) = &self.battle {
                    for t in b.tanks.iter().filter(|t| t.owner == p.id && !t.eliminated) {
                        draft.squad[t.slot as usize] = Some(t.class);
                        draft.carried[t.slot as usize] = Some(t.class);
                    }
                }
            }
            p.draft = draft;
            p.ready = false;
            p.squad.clear();
            if !eco.keep_budget {
                p.budget = eco.initial_budget;
            }
            if !eco.keep_inventory {
                p.inventory = Inventory::default();
            }
            p.budget = p.budget.max(eco.min_round_budget);
        }
        self.round += 1;
        self.battle = None;
        self.phase = Phase::Procurement;
        self.events.push(GameEvent::RoundPrepared { round: self.round });
    }

    /// Players ordered by rounds won, then budget: the overall standings of the session.
    pub fn standings(&self) -> Vec<PlayerId> {
        let mut ids: Vec<PlayerId> = self.players.iter().map(|p| p.id).collect();
        ids.sort_by_key(|id| {
            let p = &self.players[id.index()];
            (std::cmp::Reverse(p.rounds_won), std::cmp::Reverse(p.budget))
        });
        ids
    }
}

pub fn wrap_angle(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut a = a % tau;
    if a > std::f32::consts::PI {
        a -= tau;
    } else if a < -std::f32::consts::PI {
        a += tau;
    }
    a
}
