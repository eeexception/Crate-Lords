#![allow(dead_code)]
use craterlords_core::prelude::*;

pub fn small_world() -> WorldGenConfig {
    WorldGenConfig { chunks_x: 5, chunks_y: 3, chunks_z: 5, ..WorldGenConfig::default() }
}

pub fn setup(format: BattleFormat, seed: u64) -> SessionSetup {
    let cfg = GameConfig::default();
    let mut s = SessionSetup::uniform(format, ControllerKind::Human, seed, &cfg);
    s.world = small_world();
    s
}

/// A session in which every player has bought four medium tanks and some supplies.
pub fn battle_session(format: BattleFormat, seed: u64) -> Session {
    let mut s = Session::new(GameConfig::default(), setup(format, seed)).unwrap();
    buy_everything(&mut s, TankClass::Medium);
    assert_eq!(s.phase, Phase::Battle);
    s
}

pub fn buy_everything(s: &mut Session, class: TankClass) {
    for i in 0..s.players.len() {
        let p = PlayerId(i as u8);
        for slot in 0..4 {
            s.submit(p, Command::SelectTank { slot, class: Some(class) }).unwrap();
        }
        s.submit(p, Command::Purchase { item: ShopItem::Diesel, quantity: 200 }).unwrap();
        s.submit(p, Command::Purchase { item: ShopItem::Tracer, quantity: 5 }).unwrap();
        s.submit(p, Command::Purchase { item: ShopItem::Shell, quantity: 10 }).unwrap();
        s.submit(p, Command::Purchase { item: ShopItem::Mortar, quantity: 3 }).unwrap();
        s.submit(p, Command::ConfirmProcurement).unwrap();
    }
}

pub const DT: f32 = 1.0 / 60.0;

/// Ends the current turn without attacking and runs until the next turn has begun.
pub fn pass_turn(s: &mut Session) {
    let turn = s.battle.as_ref().unwrap().turn;
    s.submit(turn.player, Command::EndTurn).unwrap();
    run_until_next_turn(s, turn.number);
}

pub fn run_until_next_turn(s: &mut Session, number: u32) {
    for _ in 0..60 * 60 {
        if s.phase != Phase::Battle || s.battle.as_ref().unwrap().turn.number != number {
            return;
        }
        s.step_static(DT);
    }
    panic!("turn {number} never finished");
}

/// Destroys a tank outright by breaking its hull.
pub fn wreck(s: &mut Session, tank: TankId) {
    s.with_battle(|b, ctx| {
        b.damage_component(ctx, tank, ComponentKind::Armour, 1e6, None);
        b.damage_component(ctx, tank, ComponentKind::Hull, 1e6, None);
    });
}
