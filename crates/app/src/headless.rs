//! Runs complete AI-against-AI sessions without a window, as fast as the machine allows.
//!
//! Usage: craterlords-headless [duel|team|ffa] [seed] [rounds] [--quiet] [--snapshot FILE]

use bevy::prelude::*;
use craterlords::{load_config, ControllersPlugin};
use craterlords_core::prelude::*;
use craterlords_sim::{headless_app_with, Authority, SimEvents};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quiet = args.iter().any(|a| a == "--quiet");
    let snapshot = args.iter().position(|a| a == "--snapshot").and_then(|i| args.get(i + 1)).cloned();
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--") && Some(*a) != snapshot.as_ref()).collect();
    let format = match positional.first().map(|s| s.as_str()) {
        Some("team") => BattleFormat::TeamBattle,
        Some("ffa") => BattleFormat::FreeForAll,
        _ => BattleFormat::Duel,
    };
    let seed: u64 = positional.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let rounds: u32 = positional.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);

    let cfg = load_config();
    let mut setup = SessionSetup::uniform(format, ControllerKind::Ai, seed, &cfg);
    setup.rounds = rounds;

    let mut app = headless_app_with(|app| {
        app.add_plugins(ControllersPlugin);
    });
    app.world_mut().resource_mut::<Authority>().start(cfg, setup).expect("valid session setup");

    let started = std::time::Instant::now();
    let mut steps: u64 = 0;
    let limit = 60 * 60 * 90 * rounds as u64;
    loop {
        app.update();
        steps += 1;
        let events = std::mem::take(&mut app.world_mut().resource_mut::<SimEvents>().events);
        let session = app.world().resource::<Authority>().session.as_ref().unwrap();
        if !quiet {
            for e in &events {
                print_event(session, e);
            }
        }
        if session.phase == Phase::SessionOver || steps >= limit {
            break;
        }
    }
    let session = app.world().resource::<Authority>().session.as_ref().unwrap();
    println!(
        "\nfinished: {:?} after {} steps ({:.0} s of game time) in {:.1} s",
        session.phase,
        steps,
        steps as f32 / 60.0,
        started.elapsed().as_secs_f32()
    );
    for id in session.standings() {
        let p = session.player(id);
        println!("  {:<8} rounds won {}  budget {}", p.name, p.rounds_won, p.budget);
    }
    if let Some(path) = snapshot {
        std::fs::write(&path, serde_json::to_string(session).unwrap()).expect("write snapshot");
        println!("snapshot written to {path}");
    }
    if session.phase != Phase::SessionOver {
        std::process::exit(1);
    }
}

fn print_event(session: &Session, e: &GameEvent) {
    let name = |p: PlayerId| session.player(p).name.clone();
    let tank = |t: TankId| {
        session.battle.as_ref().map(|b| format!("{}'s {:?} #{}", name(b.tank(t).owner), b.tank(t).class, b.tank(t).slot + 1)).unwrap_or_default()
    };
    match e {
        GameEvent::BattleStarted { round, seed } => println!("== round {round}, battlefield seed {seed}"),
        GameEvent::TurnStarted { turn, tank: t, .. } => println!("turn {turn}: {}", tank(*t)),
        GameEvent::WeaponFired { weapon, .. } => println!("  fires {weapon:?}"),
        GameEvent::TankMoved { distance, .. } => println!("  moved {distance:.1} m"),
        GameEvent::ProjectileImpacted { target, .. } => println!("  impact on {target:?}"),
        GameEvent::ComponentDestroyed { tank: t, component, critical } => {
            println!("  {} loses {}{}", tank(*t), component.label(), if *critical { " (critical!)" } else { "" })
        }
        GameEvent::TankEliminated { tank: t, wrecked, .. } => println!("  {} is {}", tank(*t), if *wrecked { "destroyed" } else { "out of action" }),
        GameEvent::BattleCompleted { winner } => println!("== battle over: {winner:?}"),
        GameEvent::RewardsDistributed { rewards } => {
            for (p, r) in rewards {
                println!("  {} earns {r}", name(*p));
            }
        }
        _ => {}
    }
}
