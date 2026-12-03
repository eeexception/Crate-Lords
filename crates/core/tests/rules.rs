mod common;
use common::*;
use craterlords_core::ballistics;
use craterlords_core::glam::{Quat, Vec3};
use craterlords_core::prelude::*;
use craterlords_core::turn::{generate_queue, tank_id};

// ------------------------------------------------------------------ setup and procurement

#[test]
fn formats_require_exactly_two_or_four_players() {
    let cfg = GameConfig::default();
    for format in BattleFormat::ALL {
        let mut s = setup(format, 1);
        assert!(Session::new(cfg.clone(), s.clone()).is_ok());
        s.players.pop();
        assert!(Session::new(cfg.clone(), s.clone()).is_err(), "three players must be refused");
    }
    assert_eq!(BattleFormat::Duel.player_count(), 2);
    assert_eq!(BattleFormat::TeamBattle.player_count(), 4);
    assert_eq!(BattleFormat::FreeForAll.player_count(), 4);
}

#[test]
fn tank_classes_have_distinct_characteristics() {
    let t = GameConfig::default().tanks;
    assert!(t.light.max_move_per_turn > t.medium.max_move_per_turn);
    assert!(t.medium.max_move_per_turn > t.heavy.max_move_per_turn);
    assert!(t.heavy.max_move_per_turn > t.artillery.max_move_per_turn);
    assert!(t.light.diesel_per_meter < t.medium.diesel_per_meter);
    assert!(t.medium.diesel_per_meter < t.heavy.diesel_per_meter);
    assert!(t.heavy.diesel_per_meter < t.artillery.diesel_per_meter);
    assert!(t.light.armour_protection < t.medium.armour_protection && t.medium.armour_protection < t.heavy.armour_protection);
    assert!(t.light.mass < t.medium.mass && t.medium.mass < t.heavy.mass);
    assert!(t.light.max_power < t.medium.max_power && t.medium.max_power < t.heavy.max_power && t.heavy.max_power < t.artillery.max_power);
}

#[test]
fn artillery_reaches_across_the_whole_battlefield() {
    let cfg = GameConfig::default();
    let size = Vec3::new(cfg.world.chunks_x as f32 * 16.0, 0.0, cfg.world.chunks_z as f32 * 16.0);
    let diagonal = size.length();
    let v = cfg.tanks.artillery.max_power;
    let range = v * v / cfg.rules.gravity; // best case, 45 degrees on level ground
    assert!(range > diagonal, "range {range} < diagonal {diagonal}");
    assert!(cfg.tanks.artillery.min_elevation_deg <= 45.0 && cfg.tanks.artillery.max_elevation_deg >= 45.0);
    let light = cfg.tanks.light.max_power;
    assert!(light * light / cfg.rules.gravity < diagonal * 0.5);
}

#[test]
fn procurement_validates_budget_and_squad() {
    let mut s = Session::new(GameConfig::default(), setup(BattleFormat::Duel, 5)).unwrap();
    let p = PlayerId(0);
    // Cannot confirm without four tanks.
    assert_eq!(s.submit(p, Command::ConfirmProcurement), Err(Reject::SquadIncomplete));
    assert_eq!(s.submit(p, Command::SelectTank { slot: 4, class: Some(TankClass::Light) }), Err(Reject::InvalidSlot));
    // Several tanks of the same class are fine.
    for slot in 0..4 {
        s.submit(p, Command::SelectTank { slot, class: Some(TankClass::Heavy) }).unwrap();
    }
    let budget = s.player(p).budget;
    let cost = s.player(p).draft.total_cost(&s.config);
    assert_eq!(cost, 4 * s.config.tanks.heavy.price);
    // Buying more than the budget allows is refused and leaves the draft unchanged.
    let too_many = ((budget - cost) / s.config.weapons.shell.price) as u32 + 1;
    assert_eq!(s.submit(p, Command::Purchase { item: ShopItem::Shell, quantity: too_many }), Err(Reject::InsufficientBudget));
    assert_eq!(s.player(p).draft.shells, 0);
    s.submit(p, Command::Purchase { item: ShopItem::Shell, quantity: too_many - 1 }).unwrap();
    // Purchases can be changed before confirming.
    s.submit(p, Command::Purchase { item: ShopItem::Shell, quantity: 4 }).unwrap();
    s.submit(p, Command::Purchase { item: ShopItem::Diesel, quantity: 50 }).unwrap();
    s.submit(p, Command::SelectTank { slot: 0, class: Some(TankClass::Light) }).unwrap();
    let cost = s.player(p).draft.total_cost(&s.config);
    s.submit(p, Command::ConfirmProcurement).unwrap();
    assert_eq!(s.player(p).budget, budget - cost);
    assert_eq!(s.player(p).inventory.shells, 4);
    assert_eq!(s.player(p).inventory.diesel, 50.0);
    assert_eq!(s.player(p).squad, vec![TankClass::Light, TankClass::Heavy, TankClass::Heavy, TankClass::Heavy]);
    assert_eq!(s.submit(p, Command::Purchase { item: ShopItem::Shell, quantity: 1 }), Err(Reject::AlreadyConfirmed));
    // The battle does not start until everyone has confirmed.
    assert_eq!(s.phase, Phase::Procurement);
    assert!(s.battle.is_none());
    assert_eq!(s.submit(p, Command::Fire), Err(Reject::WrongPhase));
    buy_one(&mut s, PlayerId(1));
    assert_eq!(s.phase, Phase::Battle);
}

fn buy_one(s: &mut Session, p: PlayerId) {
    for slot in 0..4 {
        s.submit(p, Command::SelectTank { slot, class: Some(TankClass::Medium) }).unwrap();
    }
    s.submit(p, Command::ConfirmProcurement).unwrap();
}

// ------------------------------------------------------------------ turn queue

fn seats(format: BattleFormat) -> Vec<(PlayerId, TeamId)> {
    (0..format.player_count()).map(|i| (PlayerId(i as u8), format.team_of(i))).collect()
}

#[test]
fn queue_contains_every_tank_exactly_once() {
    for format in BattleFormat::ALL {
        let q = generate_queue(format, &seats(format), &mut Rng64::new(3));
        assert_eq!(q.len(), format.player_count() * 4);
        let mut sorted = q.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), q.len());
    }
}

#[test]
fn queue_order_is_randomised_per_battle() {
    let mut player_orders = std::collections::HashSet::new();
    let mut tank_orders = std::collections::HashSet::new();
    for seed in 0..40 {
        let q = generate_queue(BattleFormat::FreeForAll, &seats(BattleFormat::FreeForAll), &mut Rng64::new(seed));
        player_orders.insert(q[..4].iter().map(|t| t.0 / 4).collect::<Vec<_>>());
        tank_orders.insert(q.iter().filter(|t| t.0 / 4 == 0).map(|t| t.0 % 4).collect::<Vec<_>>());
        // Players take turns one tank at a time, in the same player order every cycle.
        for i in 0..q.len() {
            assert_eq!(q[i].0 / 4, q[i % 4].0 / 4);
        }
    }
    assert!(player_orders.len() > 5, "player order should vary");
    assert!(tank_orders.len() > 5, "tank order should vary");
}

#[test]
fn team_battle_queue_alternates_teams() {
    let format = BattleFormat::TeamBattle;
    let mut starts = std::collections::HashSet::new();
    for seed in 0..40 {
        let q = generate_queue(format, &seats(format), &mut Rng64::new(seed));
        let team = |t: TankId| format.team_of(t.index() / 4);
        starts.insert(team(q[0]));
        for i in 0..q.len() {
            let next = q[(i + 1) % q.len()];
            assert_ne!(team(q[i]), team(next), "same team twice in a row at {i}");
        }
    }
    assert_eq!(starts.len(), 2, "starting team should be random");
}

#[test]
fn queue_is_fixed_repeats_and_skips_eliminated_tanks() {
    let mut s = battle_session(BattleFormat::FreeForAll, 21);
    let queue = s.battle.as_ref().unwrap().queue.clone();
    assert_eq!(s.battle.as_ref().unwrap().turn.tank, queue[0]);
    // First pass: every tank in order.
    for expected in queue.iter().skip(1) {
        pass_turn(&mut s);
        assert_eq!(s.battle.as_ref().unwrap().turn.tank, *expected);
    }
    // Wraps around to the beginning without reshuffling.
    pass_turn(&mut s);
    assert_eq!(s.battle.as_ref().unwrap().turn.tank, queue[0]);
    assert_eq!(s.battle.as_ref().unwrap().queue, queue);
    // Destroyed tanks are skipped; the queue itself is not changed.
    wreck(&mut s, queue[1]);
    wreck(&mut s, queue[2]);
    pass_turn(&mut s);
    assert_eq!(s.battle.as_ref().unwrap().turn.tank, queue[3]);
    assert_eq!(s.battle.as_ref().unwrap().queue, queue);
    // A player with no tanks left is skipped entirely.
    let gone = s.battle.as_ref().unwrap().tank(queue[4]).owner;
    for slot in 0..4 {
        wreck(&mut s, tank_id(gone, slot));
    }
    for _ in 0..20 {
        pass_turn(&mut s);
        assert_ne!(s.battle.as_ref().unwrap().turn.player, gone);
    }
}

// ------------------------------------------------------------------ commands

#[test]
fn commands_are_validated_against_turn_ownership_and_phase() {
    let mut s = battle_session(BattleFormat::Duel, 8);
    let active = s.active_player().unwrap();
    let other = PlayerId(1 - active.0);
    assert_eq!(s.submit(other, Command::Fire), Err(Reject::NotYourTurn));
    assert_eq!(s.submit(other, Command::Drive { throttle: 1.0, steer: 0.0 }), Err(Reject::NotYourTurn));
    assert_eq!(s.submit(other, Command::EndTurn), Err(Reject::NotYourTurn));
    assert_eq!(s.submit(PlayerId(9), Command::EndTurn), Err(Reject::UnknownPlayer));
    assert_eq!(s.submit(active, Command::ConfirmProcurement), Err(Reject::WrongPhase));
    assert_eq!(s.submit(active, Command::NextRound), Err(Reject::WrongPhase));
    assert_eq!(s.submit(active, Command::SelectWeapon(WeaponKind::Tracer)), Err(Reject::WeaponNotSelectable));
    assert_eq!(s.submit(active, Command::Aim { yaw: f32::NAN, pitch: 0.0 }), Err(Reject::InvalidValue));
    // Elevation is clamped to what the tank class allows.
    s.submit(active, Command::Aim { yaw: 0.3, pitch: 3.0 }).unwrap();
    let t = s.battle.as_ref().unwrap().active_tank().clone();
    let max = s.config.tanks.get(t.class).max_elevation_deg.to_radians();
    assert!((t.barrel_pitch - max).abs() < 1e-5);
    // Driving is only possible in movement mode.
    s.submit(active, Command::SetMode(ControlMode::Aiming)).unwrap();
    assert_eq!(s.submit(active, Command::Drive { throttle: 1.0, steer: 0.0 }), Err(Reject::WrongMode));
    // After the main attack the tank can no longer be controlled.
    s.submit(active, Command::Fire).unwrap();
    assert_eq!(s.submit(active, Command::Fire), Err(Reject::NotControllable));
    assert_eq!(s.submit(active, Command::EndTurn), Err(Reject::NotControllable));
}

#[test]
fn firing_consumes_ammunition_and_needs_it() {
    let mut s = battle_session(BattleFormat::Duel, 8);
    let p = s.active_player().unwrap();
    let before = s.player(p).inventory;
    s.submit(p, Command::FireTracer).unwrap();
    assert_eq!(s.player(p).inventory.tracers, before.tracers - 1);
    assert_eq!(s.player(p).inventory.shells, before.shells);
    // Control comes back after the tracer lands; the turn has not ended.
    let turn = s.battle.as_ref().unwrap().turn.number;
    for _ in 0..3000 {
        s.step_static(DT);
        if s.battle.as_ref().unwrap().turn.phase == TurnPhase::Control {
            break;
        }
    }
    let b = s.battle.as_ref().unwrap();
    assert_eq!(b.turn.phase, TurnPhase::Control);
    assert_eq!(b.turn.number, turn);
    assert!(!b.turn.attacked);
    // Selecting the mortar and firing uses a mortar round.
    s.submit(p, Command::SelectWeapon(WeaponKind::Mortar)).unwrap();
    s.submit(p, Command::Fire).unwrap();
    assert_eq!(s.player(p).inventory.mortars, before.mortars - 1);
    // With nothing left, firing is refused.
    run_until_next_turn(&mut s, turn);
    let p2 = s.active_player().unwrap();
    s.players[p2.index()].inventory.shells = 0;
    s.players[p2.index()].inventory.tracers = 0;
    assert_eq!(s.submit(p2, Command::Fire), Err(Reject::NoAmmunition));
    assert_eq!(s.submit(p2, Command::FireTracer), Err(Reject::NoAmmunition));
}

// ------------------------------------------------------------------ movement

/// Moves the active tank as a physics engine would: `speed` m/s along its forward axis.
fn drive_ticks(s: &mut Session, ticks: usize, speed: f32) {
    for _ in 0..ticks {
        s.step(DT);
        let b = s.battle.as_ref().unwrap();
        let mut updates = b.static_updates();
        let t = b.active_tank();
        let cmd = b.drive_command(&s.config, &s.players, t.id);
        let v = t.forward() * if cmd.forward_speed != 0.0 { speed } else { 0.0 };
        updates[t.id.index()].pos = t.pos + v * DT;
        s.apply_physics(DT, &updates);
    }
}

#[test]
fn powered_movement_costs_diesel_and_respects_the_turn_limit() {
    let mut s = battle_session(BattleFormat::Duel, 31);
    let p = s.active_player().unwrap();
    let tcfg = s.config.tanks.medium.clone();
    let diesel0 = s.player(p).inventory.diesel;
    assert_eq!(s.battle.as_ref().unwrap().turn.move_left, tcfg.max_move_per_turn);

    s.submit(p, Command::Drive { throttle: 1.0, steer: 0.0 }).unwrap();
    drive_ticks(&mut s, 60, tcfg.move_speed);
    let moved = tcfg.max_move_per_turn - s.battle.as_ref().unwrap().turn.move_left;
    assert!((moved - tcfg.move_speed).abs() < 0.05, "moved {moved}");
    let used = diesel0 - s.player(p).inventory.diesel;
    assert!((used - moved * tcfg.diesel_per_meter).abs() < 0.01, "diesel follows distance, used {used}");

    // Holding the key against a wall moves nothing and costs nothing.
    let d = s.player(p).inventory.diesel;
    drive_ticks(&mut s, 60, 0.0);
    assert_eq!(s.player(p).inventory.diesel, d);

    // The allowance for the turn cannot be exceeded, however much diesel is left.
    drive_ticks(&mut s, 60 * 20, tcfg.move_speed);
    let b = s.battle.as_ref().unwrap();
    assert_eq!(b.turn.move_left, 0.0);
    assert!(s.player(p).inventory.diesel > 0.0);
    assert_eq!(b.drive_command(&s.config, &s.players, b.turn.tank).forward_speed, 0.0);
    let total_used = diesel0 - s.player(p).inventory.diesel;
    assert!((total_used - tcfg.max_move_per_turn * tcfg.diesel_per_meter).abs() < 0.05);
    assert_eq!(s.submit(p, Command::Drive { throttle: 1.0, steer: 0.0 }), Err(Reject::MovementAllowanceSpent));

    // The allowance is reset, not accumulated, on that player's next turn.
    pass_turn(&mut s);
    pass_turn(&mut s);
    assert_eq!(s.battle.as_ref().unwrap().turn.move_left, tcfg.max_move_per_turn);
}

#[test]
fn being_pushed_around_is_free() {
    let mut s = battle_session(BattleFormat::Duel, 31);
    let p = s.active_player().unwrap();
    let diesel = s.player(p).inventory.diesel;
    let allowance = s.battle.as_ref().unwrap().turn.move_left;
    // No drive command: an explosion or a slope moves the tank 10 m.
    for _ in 0..60 {
        s.step(DT);
        let b = s.battle.as_ref().unwrap();
        let mut updates = b.static_updates();
        let t = b.active_tank();
        updates[t.id.index()].pos = t.pos + t.forward() * (10.0 * DT);
        s.apply_physics(DT, &updates);
    }
    assert_eq!(s.player(p).inventory.diesel, diesel);
    assert_eq!(s.battle.as_ref().unwrap().turn.move_left, allowance);
}

#[test]
fn no_diesel_means_no_powered_movement() {
    let mut s = battle_session(BattleFormat::Duel, 31);
    let p = s.active_player().unwrap();
    s.players[p.index()].inventory.diesel = 1.0;
    s.submit(p, Command::Drive { throttle: 1.0, steer: 0.0 }).unwrap();
    drive_ticks(&mut s, 120, 5.0);
    assert_eq!(s.player(p).inventory.diesel, 0.0);
    let b = s.battle.as_ref().unwrap();
    assert!(b.turn.move_left > 20.0, "stopped by diesel, not by the allowance");
    assert_eq!(b.drive_command(&s.config, &s.players, b.turn.tank).forward_speed, 0.0);
    assert_eq!(s.submit(p, Command::Drive { throttle: 1.0, steer: 0.0 }), Err(Reject::NoDiesel));
}

// ------------------------------------------------------------------ components

#[test]
fn component_damage_and_functional_states() {
    let mut s = battle_session(BattleFormat::Duel, 4);
    let id = s.battle.as_ref().unwrap().turn.tank;
    let rules = s.config.rules.clone();
    let dmg = |s: &mut Session, kind, amount| {
        s.with_battle(|b, ctx| b.damage_component(ctx, id, kind, amount, None));
    };
    let tank = |s: &Session| s.battle.as_ref().unwrap().tank(id).clone();

    // Damage without destruction: still fully functional, component hp reduced.
    dmg(&mut s, ComponentKind::Engine, 10.0);
    let t = tank(&s);
    assert_eq!(t.component(ComponentKind::Engine).hp, t.component(ComponentKind::Engine).max_hp - 10.0);
    assert!(t.mobility(&rules).can_move && t.can_fire() && !t.eliminated);
    assert!(t.mobility(&rules).speed_factor < 1.0, "a damaged engine is slower");

    // One track gone: slower, but mobile.
    dmg(&mut s, ComponentKind::LeftTrack, 1e6);
    let t = tank(&s);
    assert!(!t.alive(ComponentKind::LeftTrack));
    assert!(t.mobility(&rules).can_move);
    assert!(t.mobility(&rules).speed_factor <= rules.one_track_speed_factor);

    // Engine destroyed: cannot move, can still fire, not eliminated.
    dmg(&mut s, ComponentKind::Engine, 1e6);
    let t = tank(&s);
    assert!(!t.mobility(&rules).can_move);
    assert!(t.can_fire());
    assert!(!t.eliminated && !t.wreck);
    let p = t.owner;
    assert_eq!(s.submit(p, Command::Drive { throttle: 1.0, steer: 0.0 }), Err(Reject::Immobilised));

    // Barrel destroyed too: neither moves nor fires, so it is out under the default rule.
    dmg(&mut s, ComponentKind::Barrel, 1e6);
    let t = tank(&s);
    assert!(!t.can_fire());
    assert!(t.eliminated && !t.wreck);
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(e, GameEvent::ComponentDestroyed { component: ComponentKind::Barrel, .. })));
    assert!(events.iter().any(|e| matches!(e, GameEvent::TankEliminated { wrecked: false, .. })));
    assert!(events.iter().any(|e| matches!(e, GameEvent::DebrisSpawned { component: ComponentKind::LeftTrack, .. })));
    assert!(!s.battle.as_ref().unwrap().debris.is_empty(), "detached parts stay on the battlefield");
}

#[test]
fn weapon_loss_leaves_mobility_and_turret_loss_is_critical() {
    let mut s = battle_session(BattleFormat::Duel, 4);
    let id = s.battle.as_ref().unwrap().turn.tank;
    s.with_battle(|b, ctx| b.damage_component(ctx, id, ComponentKind::Turret, 1e6, None));
    let t = s.battle.as_ref().unwrap().tank(id).clone();
    assert!(!t.can_fire());
    assert!(!t.alive(ComponentKind::Barrel), "the barrel goes with the turret");
    assert!(t.mobility(&s.config.rules).can_move);
    assert!(!t.eliminated);
    assert_eq!(s.submit(t.owner, Command::Fire), Err(Reject::CannotFire));
    s.submit(t.owner, Command::Drive { throttle: 1.0, steer: 0.0 }).unwrap();
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(e, GameEvent::ComponentDestroyed { component: ComponentKind::Turret, critical: true, .. })));
}

#[test]
fn elimination_rule_is_configurable() {
    let mut cfg = GameConfig::default();
    cfg.rules.elimination = EliminationRule::CannotFire;
    let mut s = Session::new(cfg, setup(BattleFormat::Duel, 4)).unwrap();
    buy_everything(&mut s, TankClass::Medium);
    let id = s.battle.as_ref().unwrap().turn.tank;
    s.with_battle(|b, ctx| b.damage_component(ctx, id, ComponentKind::Barrel, 1e6, None));
    assert!(s.battle.as_ref().unwrap().tank(id).eliminated);
}

#[test]
fn ammunition_explosion_wrecks_the_tank() {
    let mut s = battle_session(BattleFormat::Duel, 4);
    let id = s.battle.as_ref().unwrap().turn.tank;
    s.drain_events();
    s.with_battle(|b, ctx| {
        b.damage_component(ctx, id, ComponentKind::Ammo, 1e6, None);
        b.detonate(ctx, Vec3::new(-500.0, 0.0, 0.0), WeaponKind::Shell, None); // flushes queued blasts
    });
    let t = s.battle.as_ref().unwrap().tank(id).clone();
    assert!(t.wreck && t.eliminated);
    assert!(t.components.iter().filter(|c| c.destroyed).count() > 1, "the blast breaks other components too");
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(e, GameEvent::ExplosionOccurred { secondary: true, .. })));
    assert!(events.iter().any(|e| matches!(e, GameEvent::ComponentDestroyed { component: ComponentKind::Ammo, critical: true, .. })));
    assert!(events.iter().any(|e| matches!(e, GameEvent::TankEliminated { wrecked: true, .. })));
    // The wreck stays where it is as an obstacle.
    assert_eq!(s.battle.as_ref().unwrap().tanks.len(), 8);
}

#[test]
fn armour_shields_internal_components_until_it_is_gone() {
    let mut s = battle_session(BattleFormat::Duel, 4);
    let (a, b_id) = {
        let b = s.battle.as_ref().unwrap();
        (b.tanks[0].id, b.tanks[1].id)
    };
    // Same blast next to two tanks, one of which has lost its armour.
    s.with_battle(|b, ctx| b.damage_component(ctx, b_id, ComponentKind::Armour, 1e6, None));
    let engine_hp = |s: &Session, id: TankId| s.battle.as_ref().unwrap().tank(id).component(ComponentKind::Engine).hp;
    let before = (engine_hp(&s, a), engine_hp(&s, b_id));
    for id in [a, b_id] {
        let center = {
            let t = s.battle.as_ref().unwrap().tank(id);
            t.pos + t.rot * Vec3::new(0.0, 0.0, 3.2)
        };
        s.with_battle(|b, ctx| b.detonate(ctx, center, WeaponKind::Shell, None));
    }
    let lost_armoured = before.0 - engine_hp(&s, a);
    let lost_bare = before.1 - engine_hp(&s, b_id);
    assert!(lost_armoured > 0.0);
    assert!(lost_bare > lost_armoured * 1.5, "bare {lost_bare} vs armoured {lost_armoured}");
}

#[test]
fn explosion_damage_depends_on_distance_and_position() {
    let mut s = battle_session(BattleFormat::Duel, 4);
    let id = s.battle.as_ref().unwrap().tanks[0].id;
    let (pos, rot) = {
        let t = s.battle.as_ref().unwrap().tank(id);
        (t.pos, t.rot)
    };
    // A blast on the left side hurts the left track more than the right one.
    s.with_battle(|b, ctx| b.detonate(ctx, pos + rot * Vec3::new(-2.5, -0.5, 0.0), WeaponKind::Shell, None));
    let t = s.battle.as_ref().unwrap().tank(id).clone();
    let left = t.component(ComponentKind::LeftTrack).health_fraction();
    let right = t.component(ComponentKind::RightTrack).health_fraction();
    assert!(left < right, "left {left} right {right}");
    // A blast far away does nothing.
    let snapshot = t.components;
    s.with_battle(|b, ctx| b.detonate(ctx, pos + Vec3::new(0.0, 30.0, 0.0), WeaponKind::Shell, None));
    assert_eq!(s.battle.as_ref().unwrap().tank(id).components, snapshot);
    // The explosion asks the physics host to push the tank.
    s.with_battle(|b, ctx| b.detonate(ctx, pos + rot * Vec3::new(-2.5, -0.5, 0.0), WeaponKind::Shell, None));
    let requests = s.take_physics_requests();
    assert!(requests.iter().any(|r| matches!(r, PhysicsRequest::Impulse { body: BodyRef::Tank(t), .. } if *t == id)));
}

// ------------------------------------------------------------------ ballistics and wind

#[test]
fn ballistic_integration_follows_gravity_and_wind() {
    let calm = ballistics::acceleration(9.81, 1.0, Wind { direction: 0.0, strength: 0.0 }, 0.15);
    assert_eq!(calm, Vec3::new(0.0, -9.81, 0.0));
    let windy = ballistics::acceleration(9.81, 1.0, Wind { direction: 0.0, strength: 10.0 }, 0.15);
    let fly = |accel: Vec3| {
        let (mut p, mut v) = (Vec3::ZERO, Vec3::new(0.0, 20.0, -20.0));
        let mut top = 0.0f32;
        while p.y >= 0.0 {
            (p, v) = ballistics::integrate(p, v, accel, DT);
            top = top.max(p.y);
        }
        (p, top)
    };
    let (land_calm, top) = fly(calm);
    let (land_windy, _) = fly(windy);
    // Analytic values: apex v^2/2g, range 2*vy*vz/g.
    assert!((top - 20.0 * 20.0 / (2.0 * 9.81)).abs() < 0.3);
    assert!((land_calm.z + 2.0 * 20.0 * 20.0 / 9.81).abs() < 0.8);
    assert!(land_calm.x.abs() < 1e-4);
    assert!(land_windy.x > 5.0, "wind pushes the shell sideways: {}", land_windy.x);
    // The solver used by AI players is exact for this integrator.
    let target = Vec3::new(30.0, 4.0, -55.0);
    let v0 = ballistics::launch_velocity(Vec3::ZERO, target, windy, 200, DT);
    let (mut p, mut v) = (Vec3::ZERO, v0);
    for _ in 0..200 {
        (p, v) = ballistics::integrate(p, v, windy, DT);
    }
    assert!((p - target).length() < 0.05, "missed by {}", (p - target).length());
}

#[test]
fn wind_is_regenerated_each_turn_and_constant_within_it() {
    let mut s = battle_session(BattleFormat::Duel, 77);
    let mut winds = Vec::new();
    for _ in 0..12 {
        let wind = s.battle.as_ref().unwrap().turn.wind;
        assert!(wind.strength >= 0.0 && wind.strength <= s.config.rules.wind_max);
        // Constant while the turn runs, including a tracer and the main attack resolving.
        let p = s.active_player().unwrap();
        let number = s.battle.as_ref().unwrap().turn.number;
        s.submit(p, Command::FireTracer).ok();
        for _ in 0..200 {
            s.step_static(DT);
            assert_eq!(s.battle.as_ref().unwrap().turn.wind, wind);
        }
        if s.battle.as_ref().unwrap().turn.phase == TurnPhase::Control {
            s.submit(p, Command::EndTurn).unwrap();
        }
        while s.battle.as_ref().unwrap().turn.number == number {
            assert_eq!(s.battle.as_ref().unwrap().turn.wind, wind);
            s.step_static(DT);
        }
        winds.push(wind);
    }
    let distinct = winds.iter().filter(|w| **w != winds[0]).count();
    assert!(distinct >= 10, "wind should change between turns");
    let events = s.drain_events();
    assert!(events.iter().filter(|e| matches!(e, GameEvent::WindChanged { .. })).count() >= 12);
}

/// Points the active tank's gun up and away from its own squad and returns the player.
fn aim_high(s: &mut Session) -> PlayerId {
    let p = s.active_player().unwrap();
    s.submit(p, Command::Aim { yaw: 0.4, pitch: 0.9 }).unwrap();
    s.submit(p, Command::SetPower(0.8)).unwrap();
    p
}

#[test]
fn tracer_and_shell_fly_the_same_path() {
    let mut a = battle_session(BattleFormat::Duel, 55);
    let mut b = a.clone();
    let pa = aim_high(&mut a);
    let pb = aim_high(&mut b);
    a.submit(pa, Command::FireTracer).unwrap();
    b.submit(pb, Command::Fire).unwrap();
    let mut steps = 0;
    loop {
        let (ba, bb) = (a.battle.as_ref().unwrap(), b.battle.as_ref().unwrap());
        match (ba.projectiles.first(), bb.projectiles.first()) {
            (Some(x), Some(y)) => {
                assert_eq!(x.pos, y.pos, "paths diverged after {steps} steps");
                assert_eq!(x.vel, y.vel);
            }
            (None, None) => break,
            _ => panic!("one projectile landed before the other at step {steps}"),
        }
        a.step_static(DT);
        b.step_static(DT);
        steps += 1;
        assert!(steps < 5000);
    }
    assert!(steps > 30, "the shot should actually fly");
    let impact = |s: &mut Session| {
        s.drain_events().into_iter().find_map(|e| match e {
            GameEvent::ProjectileImpacted { position, .. } => Some(position),
            _ => None,
        })
    };
    assert_eq!(impact(&mut a), impact(&mut b));
    // The tracer destroyed nothing; the shell left a crater.
    assert!(a.battle.as_ref().unwrap().world != b.battle.as_ref().unwrap().world);
    assert_eq!(a.battle.as_ref().unwrap().world, battle_session(BattleFormat::Duel, 55).battle.unwrap().world);
}

#[test]
fn shell_lifecycle_spawn_flight_impact_explosion() {
    let mut s = battle_session(BattleFormat::Duel, 55);
    let p = aim_high(&mut s);
    let turn = s.battle.as_ref().unwrap().turn.number;
    s.drain_events();
    s.submit(p, Command::Fire).unwrap();
    assert_eq!(s.battle.as_ref().unwrap().projectiles.len(), 1);
    assert!(matches!(s.battle.as_ref().unwrap().turn.phase, TurnPhase::Resolving { .. }));
    run_until_next_turn(&mut s, turn);
    let b = s.battle.as_ref().unwrap();
    assert!(b.projectiles.is_empty());
    assert_eq!(b.turn.number, turn + 1, "the next turn starts after the attack is resolved");
    let events = s.drain_events();
    let order: Vec<usize> = [
        events.iter().position(|e| matches!(e, GameEvent::WeaponFired { weapon: WeaponKind::Shell, .. })),
        events.iter().position(|e| matches!(e, GameEvent::ProjectileSpawned { .. })),
        events.iter().position(|e| matches!(e, GameEvent::ProjectileImpacted { .. })),
        events.iter().position(|e| matches!(e, GameEvent::ExplosionOccurred { secondary: false, .. })),
        events.iter().position(|e| matches!(e, GameEvent::TerrainModified { .. })),
        events.iter().position(|e| matches!(e, GameEvent::TurnCompleted { attacked: true, .. })),
        events.iter().position(|e| matches!(e, GameEvent::TurnStarted { .. })),
    ]
    .into_iter()
    .map(|o| o.expect("event missing"))
    .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "events out of order: {order:?}");
}

#[test]
fn mortar_bounces_then_explodes_on_its_timer() {
    let mut s = battle_session(BattleFormat::Duel, 55);
    let p = aim_high(&mut s);
    s.submit(p, Command::SetPower(0.35)).unwrap();
    s.submit(p, Command::SelectWeapon(WeaponKind::Mortar)).unwrap();
    s.drain_events();
    s.submit(p, Command::Fire).unwrap();
    let CollisionResponse::Bounce { fuse, .. } = s.config.weapons.mortar.response else { panic!() };
    let mut time = 0.0;
    let mut events = Vec::new();
    while !s.battle.as_ref().unwrap().projectiles.is_empty() {
        s.step_static(DT);
        time += DT;
        events.extend(s.drain_events());
        assert!(time < fuse + 1.0);
    }
    assert!((time - fuse).abs() < 0.1, "exploded after {time}s, fuse is {fuse}s");
    assert!(events.iter().any(|e| matches!(e, GameEvent::ProjectileBounced { .. })), "it should bounce at least once");
    assert!(events.iter().any(|e| matches!(e, GameEvent::ProjectileImpacted { target: HitTarget::Timer, .. })));
    assert!(events.iter().any(|e| matches!(e, GameEvent::ExplosionOccurred { .. })));
}

#[test]
fn direct_hit_damages_the_component_that_was_struck() {
    let mut s = battle_session(BattleFormat::Duel, 55);
    let p = s.active_player().unwrap();
    let shooter = s.battle.as_ref().unwrap().turn.tank;
    // Put an enemy tank 20 m straight ahead, level with the gun, and shoot flat.
    let victim = s.battle.as_ref().unwrap().tanks.iter().find(|t| t.owner != p).unwrap().id;
    s.with_battle(|b, _| {
        let st = b.tank(shooter).clone();
        let pos = st.pos + st.forward() * 20.0 + Vec3::Y * 30.0;
        b.tanks[shooter.index()].pos.y += 30.0;
        b.tanks[victim.index()].pos = pos;
        b.tanks[victim.index()].rot = Quat::IDENTITY;
    });
    s.submit(p, Command::Aim { yaw: 0.0, pitch: 0.05 }).unwrap();
    s.submit(p, Command::SetPower(1.0)).unwrap();
    s.drain_events();
    s.submit(p, Command::Fire).unwrap();
    let mut events = Vec::new();
    for _ in 0..300 {
        s.step_static(DT);
        events.extend(s.drain_events());
    }
    let hit = events.iter().find_map(|e| match e {
        GameEvent::ProjectileImpacted { target: HitTarget::Tank { tank, component }, .. } => Some((*tank, *component)),
        _ => None,
    });
    let (tank, _component) = hit.expect("the shell should strike the tank");
    assert_eq!(tank, victim);
    let v = s.battle.as_ref().unwrap().tank(victim);
    assert!(v.components.iter().any(|c| c.hp < c.max_hp));
    assert!(s.battle.as_ref().unwrap().stats[p.index()].damage_dealt > 0.0);
}

// ------------------------------------------------------------------ victory, rewards, rounds

#[test]
fn duel_ends_when_one_player_has_no_tanks_left() {
    let mut s = battle_session(BattleFormat::Duel, 12);
    for slot in 0..4 {
        assert_eq!(s.phase, Phase::Battle);
        wreck(&mut s, tank_id(PlayerId(1), slot));
        pass_turn_if_battle(&mut s);
    }
    assert_eq!(s.phase, Phase::Results);
    let r = s.results.clone().unwrap();
    assert_eq!(r.winner, Winner::Player(PlayerId(0)));
    assert!(r.players[0].won && !r.players[1].won);
    assert_eq!(r.players[0].surviving.len(), 4);
    assert_eq!(r.players[1].destroyed.len(), 4);
}

fn pass_turn_if_battle(s: &mut Session) {
    if s.phase != Phase::Battle {
        return;
    }
    let turn = s.battle.as_ref().unwrap().turn;
    if turn.phase == TurnPhase::Control {
        s.submit(turn.player, Command::EndTurn).unwrap();
    }
    run_until_next_turn(s, turn.number);
}

#[test]
fn team_battle_needs_both_opponents_eliminated() {
    let mut s = battle_session(BattleFormat::TeamBattle, 12);
    // Players 0 and 1 are a team; 2 and 3 the other.
    assert!(!s.are_hostile(PlayerId(0), PlayerId(1)));
    assert!(s.are_hostile(PlayerId(0), PlayerId(2)));
    for slot in 0..4 {
        wreck(&mut s, tank_id(PlayerId(2), slot));
    }
    pass_turn_if_battle(&mut s);
    assert_eq!(s.phase, Phase::Battle, "one opponent remains");
    for slot in 0..4 {
        wreck(&mut s, tank_id(PlayerId(3), slot));
    }
    pass_turn_if_battle(&mut s);
    assert_eq!(s.phase, Phase::Results);
    let r = s.results.clone().unwrap();
    assert_eq!(r.winner, Winner::Team(TeamId(0)));
    assert!(r.players[0].won && r.players[1].won && !r.players[2].won && !r.players[3].won);
}

#[test]
fn free_for_all_last_player_standing_wins() {
    let mut s = battle_session(BattleFormat::FreeForAll, 12);
    for p in [0u8, 1, 3] {
        for slot in 0..4 {
            wreck(&mut s, tank_id(PlayerId(p), slot));
        }
        pass_turn_if_battle(&mut s);
        assert_eq!(s.phase == Phase::Results, p == 3);
    }
    assert_eq!(s.results.as_ref().unwrap().winner, Winner::Player(PlayerId(2)));
}

#[test]
fn rewards_are_paid_and_the_next_round_can_start() {
    let mut s = battle_session(BattleFormat::Duel, 12);
    let budgets: Vec<i64> = s.players.iter().map(|p| p.budget).collect();
    let shells = s.player(PlayerId(0)).inventory.shells;
    // Player 0 earns credit for the kills.
    s.with_battle(|b, ctx| {
        for slot in 0..4 {
            let id = tank_id(PlayerId(1), slot);
            b.damage_component(ctx, id, ComponentKind::Armour, 1e6, Some(PlayerId(0)));
            b.damage_component(ctx, id, ComponentKind::Hull, 1e6, Some(PlayerId(0)));
        }
    });
    pass_turn_if_battle(&mut s);
    assert_eq!(s.phase, Phase::Results);
    let r = s.results.clone().unwrap();
    let eco = &s.config.economy;
    assert_eq!(r.players[0].stats.eliminations, 4);
    assert!(r.players[0].reward >= eco.reward_participation + eco.reward_win + 4 * eco.reward_per_elimination);
    assert_eq!(r.players[1].reward, eco.reward_participation);
    assert_eq!(s.player(PlayerId(0)).budget, budgets[0] + r.players[0].reward);
    assert_eq!(s.player(PlayerId(1)).budget, budgets[1] + r.players[1].reward);
    assert!(!r.final_round);
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(e, GameEvent::BattleCompleted { winner: Winner::Player(PlayerId(0)) })));
    assert!(events.iter().any(|e| matches!(e, GameEvent::RewardsDistributed { .. })));

    // Next round: procurement again, budget and unused supplies carried over, new squad needed.
    let seed1 = s.battle.as_ref().unwrap().seed;
    let queue1 = s.battle.as_ref().unwrap().queue.clone();
    s.submit(PlayerId(1), Command::NextRound).unwrap();
    assert_eq!(s.phase, Phase::Procurement);
    assert_eq!(s.round, 2);
    assert_eq!(s.player(PlayerId(0)).inventory.shells, shells);
    assert!(!s.player(PlayerId(0)).draft.squad_complete());
    buy_everything(&mut s, TankClass::Light);
    assert_eq!(s.phase, Phase::Battle);
    let b = s.battle.as_ref().unwrap();
    assert_ne!(b.seed, seed1, "a new battlefield is generated");
    assert_eq!(b.queue.len(), queue1.len());
    assert_eq!(b.turn.number, 1);
    assert!(b.tanks.iter().all(|t| !t.eliminated && t.class == TankClass::Light));
}

#[test]
fn session_ends_after_the_configured_number_of_rounds() {
    let mut setup = setup(BattleFormat::Duel, 3);
    setup.rounds = 1;
    let mut s = Session::new(GameConfig::default(), setup).unwrap();
    buy_everything(&mut s, TankClass::Medium);
    for slot in 0..4 {
        wreck(&mut s, tank_id(PlayerId(0), slot));
    }
    pass_turn_if_battle(&mut s);
    assert!(s.results.as_ref().unwrap().final_round);
    s.submit(PlayerId(0), Command::NextRound).unwrap();
    assert_eq!(s.phase, Phase::SessionOver);
    assert_eq!(s.standings()[0], PlayerId(1));
}

// ------------------------------------------------------------------ serialization

#[test]
fn state_commands_and_events_serialize() {
    let mut s = battle_session(BattleFormat::TeamBattle, 91);
    let p = aim_high(&mut s);
    s.submit(p, Command::Fire).unwrap();
    for _ in 0..40 {
        s.step_static(DT);
    }
    // Full snapshot in the middle of a shell's flight. Events already produced are
    // delivered separately and are not part of the snapshot.
    s.drain_events();
    let json = serde_json::to_string(&s).unwrap();
    let mut restored: Session = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, s);
    // Both copies continue identically, random numbers included.
    for _ in 0..1500 {
        s.step_static(DT);
        restored.step_static(DT);
    }
    s.drain_events();
    restored.drain_events();
    assert_eq!(restored, s);
    assert!(s.battle.as_ref().unwrap().turn.number > 1);

    let commands = vec![
        Command::SelectTank { slot: 2, class: Some(TankClass::Artillery) },
        Command::Purchase { item: ShopItem::Diesel, quantity: 30 },
        Command::Drive { throttle: 0.5, steer: -1.0 },
        Command::Aim { yaw: 0.25, pitch: 0.5 },
        Command::Fire,
    ];
    let back: Vec<Command> = serde_json::from_str(&serde_json::to_string(&commands).unwrap()).unwrap();
    assert_eq!(back, commands);

    let mut fresh = battle_session(BattleFormat::Duel, 2);
    let events = fresh.drain_events();
    assert!(!events.is_empty());
    let back: Vec<GameEvent> = serde_json::from_str(&serde_json::to_string(&events).unwrap()).unwrap();
    assert_eq!(back, events);

    let cfg = GameConfig::default();
    assert_eq!(GameConfig::from_ron(&cfg.to_ron()).unwrap(), cfg);
}

#[test]
fn identical_seeds_and_commands_replay_identically() {
    let run = || {
        let mut s = battle_session(BattleFormat::FreeForAll, 2024);
        for i in 0..6 {
            let p = s.active_player().unwrap();
            s.submit(p, Command::Aim { yaw: 0.2 * i as f32, pitch: 0.7 }).unwrap();
            let n = s.battle.as_ref().unwrap().turn.number;
            s.submit(p, Command::Fire).unwrap();
            run_until_next_turn(&mut s, n);
            if s.phase != Phase::Battle {
                break;
            }
        }
        s.drain_events();
        s
    };
    assert_eq!(run(), run());
}
