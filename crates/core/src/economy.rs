//! Budgets, shared inventories and procurement drafts.

use crate::command::ShopItem;
use crate::config::{GameConfig, TankClass, WeaponKind};
use crate::ids::{PlayerId, TeamId, TANKS_PER_PLAYER};
use crate::session::ControllerKind;
use serde::{Deserialize, Serialize};

/// Consumables shared by all four tanks of one player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Inventory {
    pub diesel: f32,
    pub tracers: u32,
    pub shells: u32,
    pub mortars: u32,
}

impl Inventory {
    pub fn ammo(&self, weapon: WeaponKind) -> u32 {
        match weapon {
            WeaponKind::Tracer => self.tracers,
            WeaponKind::Shell => self.shells,
            WeaponKind::Mortar => self.mortars,
        }
    }

    pub fn ammo_mut(&mut self, weapon: WeaponKind) -> &mut u32 {
        match weapon {
            WeaponKind::Tracer => &mut self.tracers,
            WeaponKind::Shell => &mut self.shells,
            WeaponKind::Mortar => &mut self.mortars,
        }
    }
}

/// What a player intends to buy. It can be changed freely until procurement is confirmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcurementDraft {
    pub squad: [Option<TankClass>; TANKS_PER_PLAYER],
    /// Slots holding a tank carried over from the previous round, which costs nothing.
    pub carried: [Option<TankClass>; TANKS_PER_PLAYER],
    pub diesel: u32,
    pub tracers: u32,
    pub shells: u32,
    pub mortars: u32,
}

impl ProcurementDraft {
    pub fn quantity(&self, item: ShopItem) -> u32 {
        match item {
            ShopItem::Diesel => self.diesel,
            ShopItem::Tracer => self.tracers,
            ShopItem::Shell => self.shells,
            ShopItem::Mortar => self.mortars,
        }
    }

    pub fn set_quantity(&mut self, item: ShopItem, q: u32) {
        match item {
            ShopItem::Diesel => self.diesel = q,
            ShopItem::Tracer => self.tracers = q,
            ShopItem::Shell => self.shells = q,
            ShopItem::Mortar => self.mortars = q,
        }
    }

    pub fn squad_complete(&self) -> bool {
        self.squad.iter().all(|s| s.is_some())
    }

    pub fn total_cost(&self, cfg: &GameConfig) -> i64 {
        let mut cost = 0;
        for (slot, class) in self.squad.iter().enumerate() {
            if let Some(class) = class {
                if self.carried[slot] != Some(*class) {
                    cost += cfg.tanks.get(*class).price;
                }
            }
        }
        cost + self.diesel as i64 * item_price(cfg, ShopItem::Diesel)
            + self.tracers as i64 * item_price(cfg, ShopItem::Tracer)
            + self.shells as i64 * item_price(cfg, ShopItem::Shell)
            + self.mortars as i64 * item_price(cfg, ShopItem::Mortar)
    }
}

pub fn item_price(cfg: &GameConfig, item: ShopItem) -> i64 {
    match item {
        ShopItem::Diesel => cfg.economy.diesel_price,
        ShopItem::Tracer => cfg.weapons.tracer.price,
        ShopItem::Shell => cfg.weapons.shell.price,
        ShopItem::Mortar => cfg.weapons.mortar.price,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerState {
    pub id: PlayerId,
    pub name: String,
    pub team: TeamId,
    pub controller: ControllerKind,
    pub budget: i64,
    pub inventory: Inventory,
    pub draft: ProcurementDraft,
    /// Procurement confirmed for the coming battle.
    pub ready: bool,
    /// The squad fielded in the current battle.
    pub squad: Vec<TankClass>,
    pub rounds_won: u32,
}
