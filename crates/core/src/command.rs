//! Gameplay commands: the only way anything outside the simulation can change the game.
//! Human input, AI, network peers, replays and tests all submit the same values.

use crate::config::{TankClass, WeaponKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShopItem {
    Diesel,
    Tracer,
    Shell,
    Mortar,
}

impl ShopItem {
    pub const ALL: [ShopItem; 4] = [ShopItem::Diesel, ShopItem::Tracer, ShopItem::Shell, ShopItem::Mortar];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlMode {
    Movement,
    Aiming,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    // Procurement
    /// Choose the tank class for one of the four squad slots (or clear it).
    SelectTank { slot: u8, class: Option<TankClass> },
    /// Set how many units of an item to buy.
    Purchase { item: ShopItem, quantity: u32 },
    ConfirmProcurement,
    // Battle, active tank only
    /// Tank movement and rotation: throttle and steering, each -1..1. Stays in effect until changed.
    Drive { throttle: f32, steer: f32 },
    SelectWeapon(WeaponKind),
    /// Turret yaw relative to the hull and barrel elevation, radians.
    Aim { yaw: f32, pitch: f32 },
    /// Firing power, 0..1 of the tank's maximum.
    SetPower(f32),
    SetMode(ControlMode),
    FireTracer,
    /// The main attack with the selected weapon. Ends the control phase.
    Fire,
    EndTurn,
    // Results
    NextRound,
}

/// Why a command was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reject {
    UnknownPlayer,
    WrongPhase,
    NotYourTurn,
    NotControllable,
    AlreadyConfirmed,
    InvalidSlot,
    InvalidValue,
    SquadIncomplete,
    InsufficientBudget,
    NoAmmunition,
    NoDiesel,
    MovementAllowanceSpent,
    Immobilised,
    CannotFire,
    WeaponNotSelectable,
    WrongMode,
}

impl std::fmt::Display for Reject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Reject::UnknownPlayer => "unknown player",
            Reject::WrongPhase => "not possible in the current phase",
            Reject::NotYourTurn => "not your turn",
            Reject::NotControllable => "the tank cannot be controlled right now",
            Reject::AlreadyConfirmed => "procurement already confirmed",
            Reject::InvalidSlot => "invalid squad slot",
            Reject::InvalidValue => "invalid value",
            Reject::SquadIncomplete => "select four tanks first",
            Reject::InsufficientBudget => "not enough budget",
            Reject::NoAmmunition => "no ammunition",
            Reject::NoDiesel => "no diesel",
            Reject::MovementAllowanceSpent => "movement allowance spent",
            Reject::Immobilised => "tank is immobilised",
            Reject::CannotFire => "weapon is out of action",
            Reject::WeaponNotSelectable => "weapon cannot be selected",
            Reject::WrongMode => "switch mode first",
        };
        f.write_str(s)
    }
}
