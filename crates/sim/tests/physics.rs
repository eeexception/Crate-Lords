//! Playable integration scenarios for the physics host, run headless.

use bevy::prelude::*;
use craterlords_core::command::Command;
use craterlords_core::voxel::Material;
use craterlords_core::glam::Vec3;
use craterlords_core::prelude::*;
use craterlords_core::tank::rest_height;
use craterlords_sim::{headless_app, Authority, CommandQueue};

fn start(format: BattleFormat, seed: u64, class: TankClass) -> App {
    let mut app = headless_app();
    let cfg = GameConfig::default();
    let mut setup = SessionSetup::uniform(format, ControllerKind::Human, seed, &cfg);
    setup.world = WorldGenConfig { chunks_x: 5, chunks_y: 3, chunks_z: 5, ..WorldGenConfig::default() };
    app.world_mut().resource_mut::<Authority>().start(cfg, setup).unwrap();
    for p in 0..format.player_count() {
        let p = PlayerId(p as u8);
        let mut q = app.world_mut().resource_mut::<CommandQueue>();
        for slot in 0..4 {
            q.push(p, Command::SelectTank { slot, class: Some(class) });
        }
        q.push(p, Command::Purchase { item: ShopItem::Diesel, quantity: 300 });
        q.push(p, Command::Purchase { item: ShopItem::Shell, quantity: 10 });
        q.push(p, Command::Purchase { item: ShopItem::Tracer, quantity: 5 });
        q.push(p, Command::ConfirmProcurement);
    }
    run(&mut app, 2);
    assert_eq!(session(&app).phase, Phase::Battle);
    app
}

fn run(app: &mut App, steps: usize) {
    for _ in 0..steps {
        app.update();
    }
}

fn session(app: &App) -> &Session {
    app.world().resource::<Authority>().session.as_ref().unwrap()
}

fn battle(app: &App) -> &Battle {
    session(app).battle.as_ref().unwrap()
}

fn send(app: &mut App, command: Command) {
    let p = session(app).active_player().unwrap();
    app.world_mut().resource_mut::<CommandQueue>().push(p, command);
}

#[test]
fn tanks_settle_on_their_tracks_and_stay_put() {
    let mut app = start(BattleFormat::Duel, 11, TankClass::Medium);
    run(&mut app, 120);
    let at_rest: Vec<Vec3> = battle(&app).tanks.iter().map(|t| t.pos).collect();
    for t in &battle(&app).tanks {
        let tcfg = session(&app).config.tanks.get(t.class);
        let ground = battle(&app).world.ground_below(t.pos.x.floor() as i32, t.pos.y as i32, t.pos.z.floor() as i32).unwrap() as f32;
        let height = t.pos.y - ground;
        assert!((height - rest_height(tcfg)).abs() < 0.2, "hull centre {height} above ground, expected {}", rest_height(tcfg));
        assert!(t.grounded);
        assert!(t.up().y > 0.98, "tank should sit level");
        assert!(t.lin_vel.length() < 0.2);
    }
    run(&mut app, 240);
    for (t, p) in battle(&app).tanks.iter().zip(&at_rest) {
        assert!((t.pos - *p).length() < 0.1, "tank drifted {}", (t.pos - *p).length());
    }
}

#[test]
fn tanks_drive_turn_and_pay_for_it() {
    let mut app = start(BattleFormat::Duel, 11, TankClass::Light);
    run(&mut app, 90);
    let id = battle(&app).turn.tank;
    let owner = battle(&app).turn.player;
    let start_pos = battle(&app).tank(id).pos;
    let diesel = session(&app).player(owner).inventory.diesel;
    let allowance = battle(&app).turn.move_left;

    send(&mut app, Command::Drive { throttle: 1.0, steer: 0.0 });
    run(&mut app, 120);
    send(&mut app, Command::Drive { throttle: 0.0, steer: 0.0 });
    run(&mut app, 30);
    let t = battle(&app).tank(id).clone();
    let moved = (t.pos - start_pos).length();
    assert!(moved > 4.0, "light tank should cover ground in two seconds, moved {moved}");
    let paid = allowance - battle(&app).turn.move_left;
    assert!(paid > 3.0 && paid < moved + 2.0, "allowance used {paid} for {moved} m");
    let used = diesel - session(&app).player(owner).inventory.diesel;
    assert!((used - paid * session(&app).config.tanks.light.diesel_per_meter).abs() < 0.2, "diesel {used} for {paid} m");

    // Turning on the spot changes heading.
    let yaw = t.yaw();
    send(&mut app, Command::Drive { throttle: 0.0, steer: 1.0 });
    run(&mut app, 60);
    send(&mut app, Command::Drive { throttle: 0.0, steer: 0.0 });
    run(&mut app, 30);
    let t = battle(&app).tank(id).clone();
    let mut turned = t.yaw() - yaw;
    if turned < -std::f32::consts::PI {
        turned += std::f32::consts::TAU;
    }
    assert!(turned > 0.5, "should turn left, turned {turned}");

    // Once stopped it stays stopped and nothing more is consumed.
    let (pos, left) = (t.pos, battle(&app).turn.move_left);
    run(&mut app, 120);
    assert!((battle(&app).tank(id).pos - pos).length() < 0.1);
    assert_eq!(battle(&app).turn.move_left, left);
}

#[test]
fn heavier_classes_are_slower() {
    let mut distances = Vec::new();
    for class in [TankClass::Light, TankClass::Medium, TankClass::Heavy, TankClass::Artillery] {
        let mut app = start(BattleFormat::Duel, 11, class);
        run(&mut app, 90);
        let id = battle(&app).turn.tank;
        let start_pos = battle(&app).tank(id).pos;
        send(&mut app, Command::Drive { throttle: 1.0, steer: 0.0 });
        run(&mut app, 90);
        distances.push((battle(&app).tank(id).pos - start_pos).length());
    }
    assert!(distances.windows(2).all(|w| w[0] > w[1]), "{distances:?}");
}

#[test]
fn tank_falls_when_the_ground_under_it_is_destroyed() {
    let mut app = start(BattleFormat::Duel, 11, TankClass::Medium);
    run(&mut app, 90);
    let id = battle(&app).tanks[3].id;
    let before = battle(&app).tank(id).pos;
    // Dig a deep shaft under the tank.
    {
        let mut authority = app.world_mut().resource_mut::<Authority>();
        let s = authority.session.as_mut().unwrap();
        s.with_battle(|b, _| {
            let (cx, cz) = (before.x.floor() as i32, before.z.floor() as i32);
            for x in cx - 4..=cx + 4 {
                for z in cz - 4..=cz + 4 {
                    for y in (before.y as i32 - 9).max(1)..before.y as i32 + 2 {
                        b.world.set(x, y, z, Material::Air);
                    }
                }
            }
        });
    }
    run(&mut app, 30);
    assert!(battle(&app).tank(id).lin_vel.y < -1.0, "tank should be falling");
    run(&mut app, 240);
    let after = battle(&app).tank(id);
    assert!(before.y - after.pos.y > 4.0, "fell only {}", before.y - after.pos.y);
    assert!(after.lin_vel.length() < 1.0, "should come to rest at the bottom");
}

#[test]
fn shell_explosion_changes_terrain_colliders_and_pushes_tanks() {
    let mut app = start(BattleFormat::Duel, 11, TankClass::Medium);
    run(&mut app, 90);
    let id = battle(&app).tanks[5].id;
    let pos = battle(&app).tank(id).pos;
    {
        let mut authority = app.world_mut().resource_mut::<Authority>();
        let s = authority.session.as_mut().unwrap();
        s.with_battle(|b, ctx| b.detonate(ctx, pos + Vec3::new(2.6, -1.2, 0.0), WeaponKind::Shell, None));
    }
    run(&mut app, 3);
    let t = battle(&app).tank(id);
    assert!(t.lin_vel.x < -0.5, "blast on the +x side pushes towards -x, got {:?}", t.lin_vel);
    assert!(t.components.iter().any(|c| c.hp < c.max_hp));
    run(&mut app, 300);
    assert!(battle(&app).tank(id).pos.y > 1.0, "tank must still rest on terrain colliders");
}

#[test]
fn detached_parts_come_to_rest_on_the_ground() {
    let mut app = start(BattleFormat::Duel, 11, TankClass::Medium);
    run(&mut app, 90);
    let id = battle(&app).tanks[2].id;
    {
        let mut authority = app.world_mut().resource_mut::<Authority>();
        let s = authority.session.as_mut().unwrap();
        s.with_battle(|b, ctx| b.damage_component(ctx, id, ComponentKind::Turret, 1e6, None));
    }
    run(&mut app, 360);
    let b = battle(&app);
    let d = &b.debris[0];
    assert_eq!(d.component, ComponentKind::Turret);
    assert!(d.lin_vel.length() < 0.5, "debris still moving: {:?}", d.lin_vel);
    // It lies on a solid surface, not inside it and not floating: something solid
    // (terrain or the tank it came from) is within a metre below its centre.
    assert!(!b.world.is_solid_at(d.pos), "debris sank into terrain at {:?}", d.pos);
    let below = b.world.raycast(d.pos, Vec3::NEG_Y, 3.5);
    let near_tank = (b.tank(id).pos - d.pos).length() < 4.0;
    assert!(below.map_or(false, |h| h.t < 1.2) || near_tank, "debris floating at {:?}", d.pos);
}

#[test]
fn full_turn_with_physics_runs_to_the_next_tank() {
    let mut app = start(BattleFormat::FreeForAll, 5, TankClass::Medium);
    run(&mut app, 90);
    let first = battle(&app).turn;
    send(&mut app, Command::Aim { yaw: 0.0, pitch: 0.8 });
    send(&mut app, Command::SetPower(0.7));
    send(&mut app, Command::Fire);
    let mut steps = 0;
    while battle(&app).turn.number == first.number {
        app.update();
        steps += 1;
        assert!(steps < 60 * 30, "turn never resolved");
    }
    assert_eq!(battle(&app).turn.tank, battle(&app).queue[1]);
    assert_eq!(battle(&app).turn.phase, TurnPhase::Control);
}
