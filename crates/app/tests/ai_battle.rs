//! The complete gameplay loop, played by AI controllers through the command interface, headless.

use craterlords::ControllersPlugin;
use craterlords_core::prelude::*;
use craterlords_sim::{headless_app_with, Authority, SimEvents};

fn play(format: BattleFormat, seed: u64, rounds: u32) -> (Session, Vec<GameEvent>) {
    let cfg = GameConfig::default();
    let mut setup = SessionSetup::uniform(format, ControllerKind::Ai, seed, &cfg);
    setup.rounds = rounds;
    setup.world = WorldGenConfig { chunks_x: 6, chunks_y: 4, chunks_z: 6, ..cfg.world.clone() };
    let mut app = headless_app_with(|app| {
        app.add_plugins(ControllersPlugin);
    });
    app.world_mut().resource_mut::<Authority>().start(cfg, setup).unwrap();
    let mut events = Vec::new();
    for _ in 0..60 * 60 * 60 * rounds as usize {
        app.update();
        events.append(&mut app.world_mut().resource_mut::<SimEvents>().events);
        if app.world().resource::<Authority>().session.as_ref().unwrap().phase == Phase::SessionOver {
            break;
        }
    }
    let session = app.world_mut().resource_mut::<Authority>().session.take().unwrap();
    (session, events)
}

fn count(events: &[GameEvent], f: impl Fn(&GameEvent) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

#[test]
fn ai_duel_plays_two_rounds_to_the_end() {
    let (session, events) = play(BattleFormat::Duel, 7, 2);
    assert_eq!(session.phase, Phase::SessionOver, "session did not finish");
    assert_eq!(count(&events, |e| matches!(e, GameEvent::ProcurementConfirmed { .. })), 4);
    assert_eq!(count(&events, |e| matches!(e, GameEvent::BattleStarted { .. })), 2);
    assert_eq!(count(&events, |e| matches!(e, GameEvent::BattleCompleted { .. })), 2);
    assert!(count(&events, |e| matches!(e, GameEvent::WeaponFired { .. })) > 10);
    assert!(count(&events, |e| matches!(e, GameEvent::TerrainModified { .. })) > 5, "shells should crater the terrain");
    assert!(count(&events, |e| matches!(e, GameEvent::ComponentDamaged { .. })) > 5, "AI should land hits");
    assert!(count(&events, |e| matches!(e, GameEvent::TankMoved { .. })) > 0, "AI should move sometimes");
    assert!(session.players.iter().all(|p| p.budget >= 0));
}

#[test]
fn ai_team_battle_respects_teams() {
    let (session, events) = play(BattleFormat::TeamBattle, 21, 1);
    assert_eq!(session.phase, Phase::SessionOver);
    let results = session.results.as_ref().unwrap();
    if let Winner::Team(team) = results.winner {
        for r in &results.players {
            assert_eq!(r.won, session.player(r.player).team == team);
        }
    }
    // Friendly fire is avoided where possible: far less damage to friends than to enemies.
    let friendly: f32 = results.players.iter().map(|r| r.stats.friendly_damage).sum();
    let hostile: f32 = results.players.iter().map(|r| r.stats.damage_dealt).sum();
    assert!(hostile > 100.0, "hostile damage {hostile}");
    assert!(friendly < hostile * 0.5, "friendly {friendly} vs hostile {hostile}");
    assert!(count(&events, |e| matches!(e, GameEvent::TurnStarted { .. })) > 16);
}

#[test]
fn ai_free_for_all_finishes() {
    let (session, _) = play(BattleFormat::FreeForAll, 5, 1);
    assert_eq!(session.phase, Phase::SessionOver);
    assert!(session.results.is_some());
}
