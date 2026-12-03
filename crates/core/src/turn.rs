//! Turn queue generation and per-turn state.

use crate::ballistics::Wind;
use crate::command::ControlMode;
use crate::ids::{PlayerId, TankId, TeamId, TANKS_PER_PLAYER};
use crate::rng::Rng64;
use crate::session::BattleFormat;
use serde::{Deserialize, Serialize};

/// The tank id of a player's squad slot. Ids are stable for the whole battle.
pub fn tank_id(player: PlayerId, slot: usize) -> TankId {
    TankId((player.0 as usize * TANKS_PER_PLAYER + slot) as u16)
}

/// Randomised order in which players take their turns.
///
/// In a team battle the teams alternate, so two players of the same team are never
/// next to each other, not even where the queue wraps around.
pub fn player_order(format: BattleFormat, players: &[(PlayerId, TeamId)], rng: &mut Rng64) -> Vec<PlayerId> {
    match format {
        BattleFormat::Duel | BattleFormat::FreeForAll => {
            let mut order: Vec<PlayerId> = players.iter().map(|p| p.0).collect();
            rng.shuffle(&mut order);
            order
        }
        BattleFormat::TeamBattle => {
            let mut teams: Vec<TeamId> = Vec::new();
            for (_, t) in players {
                if !teams.contains(t) {
                    teams.push(*t);
                }
            }
            rng.shuffle(&mut teams);
            let mut members: Vec<Vec<PlayerId>> = teams
                .iter()
                .map(|t| players.iter().filter(|p| p.1 == *t).map(|p| p.0).collect::<Vec<_>>())
                .collect();
            for m in &mut members {
                rng.shuffle(m);
            }
            let per_team = members.iter().map(|m| m.len()).max().unwrap_or(0);
            let mut order = Vec::new();
            for i in 0..per_team {
                for m in &members {
                    if let Some(p) = m.get(i) {
                        order.push(*p);
                    }
                }
            }
            order
        }
    }
}

/// Builds the single global turn queue for a battle: a random player order, a random
/// tank order for each player, interleaved so players take turns one tank at a time.
/// Every tank appears exactly once. The queue is never changed afterwards.
pub fn generate_queue(format: BattleFormat, players: &[(PlayerId, TeamId)], rng: &mut Rng64) -> Vec<TankId> {
    let order = player_order(format, players, rng);
    let tank_orders: Vec<Vec<usize>> = order
        .iter()
        .map(|_| {
            let mut slots: Vec<usize> = (0..TANKS_PER_PLAYER).collect();
            rng.shuffle(&mut slots);
            slots
        })
        .collect();
    let mut queue = Vec::with_capacity(order.len() * TANKS_PER_PLAYER);
    for round in 0..TANKS_PER_PLAYER {
        for (i, player) in order.iter().enumerate() {
            queue.push(tank_id(*player, tank_orders[i][round]));
        }
    }
    queue
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TurnPhase {
    /// The player controls the active tank.
    Control,
    /// A tracer is in flight; control resumes when it lands.
    TracerFlight,
    /// The main attack (or the end of the turn) is playing out.
    Resolving { elapsed: f32, quiet: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnState {
    /// Counts turns from 1.
    pub number: u32,
    pub queue_pos: usize,
    pub tank: TankId,
    pub player: PlayerId,
    pub time_left: f32,
    /// Metres of powered movement still allowed this turn.
    pub move_left: f32,
    pub wind: Wind,
    pub phase: TurnPhase,
    pub mode: ControlMode,
    pub attacked: bool,
}
