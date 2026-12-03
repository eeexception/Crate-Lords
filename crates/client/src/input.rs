//! Input handling. Devices are read in one place and turned into platform-independent
//! [`Actions`]; a second system turns those actions into gameplay commands for the
//! simulation. Touch and gamepad support only need another system that fills `Actions`.

use crate::{local_human, ClientSettings, LocalView, Screen};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use craterlords_core::command::Command;
use craterlords_core::prelude::*;
use craterlords_sim::{Authority, CommandQueue, SimEvents};

/// What the player wants to do this frame, independent of the device used.
#[derive(Resource, Default, Debug)]
pub struct Actions {
    /// x: steer (left positive), y: throttle (forward positive). In aiming mode y changes power.
    pub move_axis: Vec2,
    /// Look or aim change in radians: x to the left, y upwards.
    pub look: Vec2,
    /// Camera zoom steps (positive zooms in).
    pub zoom: f32,
    /// Rate of change of firing power, -1..1.
    pub power: f32,
    pub fire: bool,
    pub fire_tracer: bool,
    pub toggle_mode: bool,
    pub select_weapon: Option<WeaponKind>,
    pub end_turn: bool,
    pub pause: bool,
}

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Actions>()
            .init_resource::<DriveState>()
            .add_systems(PreUpdate, (read_devices, grab_cursor).after(bevy::input::InputSystems))
            .add_systems(Update, (issue_commands, report_rejections));
    }
}

/// Desktop bindings: keyboard and mouse.
fn read_devices(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    settings: Res<ClientSettings>,
    screen: Res<Screen>,
    view: Res<LocalView>,
    time: Res<Time>,
    mut actions: ResMut<Actions>,
) {
    *actions = Actions::default();
    actions.pause = keys.just_pressed(KeyCode::Escape);
    if *screen != Screen::Battle || view.paused {
        return;
    }
    let axis = |neg: &[KeyCode], pos: &[KeyCode]| {
        (pos.iter().any(|k| keys.pressed(*k)) as i32 - neg.iter().any(|k| keys.pressed(*k)) as i32) as f32
    };
    actions.move_axis = Vec2::new(axis(&[KeyCode::KeyD], &[KeyCode::KeyA]), axis(&[KeyCode::KeyS], &[KeyCode::KeyW]));

    let fine = if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) { 0.2 } else { 1.0 };
    let sens = 0.0022 * settings.mouse_sensitivity;
    let invert = if settings.invert_y { -1.0 } else { 1.0 };
    actions.look = Vec2::new(-motion.delta.x * sens, -motion.delta.y * sens * invert);
    // Arrow keys give slow, precise control.
    let key_rate = 0.6 * fine * time.delta_secs();
    actions.look.x += axis(&[KeyCode::ArrowRight], &[KeyCode::ArrowLeft]) * key_rate;
    actions.look.y += axis(&[KeyCode::ArrowDown], &[KeyCode::ArrowUp]) * key_rate;

    actions.zoom = scroll.delta.y.clamp(-3.0, 3.0);
    actions.power = axis(&[KeyCode::KeyQ], &[KeyCode::KeyE]) * fine;
    actions.fire = keys.just_pressed(KeyCode::Space) || buttons.just_pressed(MouseButton::Left);
    actions.fire_tracer = keys.just_pressed(KeyCode::KeyT);
    actions.toggle_mode = keys.just_pressed(KeyCode::Tab) || buttons.just_pressed(MouseButton::Right);
    actions.end_turn = keys.just_pressed(KeyCode::Enter);
    if keys.just_pressed(KeyCode::Digit1) {
        actions.select_weapon = Some(WeaponKind::Shell);
    } else if keys.just_pressed(KeyCode::Digit2) {
        actions.select_weapon = Some(WeaponKind::Mortar);
    }
}

/// The mouse steers the camera and the gun during a battle, so the cursor is captured
/// there and released for menus.
fn grab_cursor(screen: Res<Screen>, view: Res<LocalView>, mut cursors: Query<(&mut CursorOptions, &Window), With<PrimaryWindow>>) {
    let Ok((mut cursor, window)) = cursors.single_mut() else { return };
    let want = *screen == Screen::Battle && !view.paused && window.focused;
    let (mode, visible) = if want { (CursorGrabMode::Locked, false) } else { (CursorGrabMode::None, true) };
    if cursor.grab_mode != mode || cursor.visible != visible {
        cursor.grab_mode = mode;
        cursor.visible = visible;
    }
}

/// The last drive command sent, so a held key does not flood the queue.
#[derive(Resource, Default)]
struct DriveState {
    sent: Vec2,
    turn: u32,
}

fn issue_commands(
    authority: Res<Authority>,
    actions: Res<Actions>,
    mut queue: ResMut<CommandQueue>,
    mut drive: ResMut<DriveState>,
    mut view: ResMut<LocalView>,
    screen: Res<Screen>,
    time: Res<Time>,
) {
    if actions.pause && *screen == Screen::Battle {
        view.paused = !view.paused;
    }
    let Some(session) = authority.session.as_ref() else { return };
    let (Some(battle), Phase::Battle) = (session.battle.as_ref(), session.phase) else { return };
    let Some(player) = local_human(session) else {
        drive.sent = Vec2::ZERO;
        return;
    };
    if battle.turn.number != drive.turn {
        drive.turn = battle.turn.number;
        drive.sent = Vec2::ZERO;
    }
    if battle.turn.phase != TurnPhase::Control {
        drive.sent = Vec2::ZERO;
        return;
    }
    if view.paused {
        if drive.sent != Vec2::ZERO {
            drive.sent = Vec2::ZERO;
            queue.push(player, Command::Drive { throttle: 0.0, steer: 0.0 });
        }
        return;
    }
    let tank = battle.active_tank();
    let mode = battle.turn.mode;

    if actions.toggle_mode {
        let next = if mode == ControlMode::Movement { ControlMode::Aiming } else { ControlMode::Movement };
        queue.push(player, Command::SetMode(next));
        drive.sent = Vec2::ZERO;
    }
    if let Some(weapon) = actions.select_weapon {
        queue.push(player, Command::SelectWeapon(weapon));
    }

    let mut power_rate = actions.power;
    match mode {
        ControlMode::Movement => {
            // Only ask to move when it can work, so the player is not spammed with refusals.
            let diesel = session.player(player).inventory.diesel;
            let can_move = tank.mobility(&session.config.rules).can_move && diesel > 0.0;
            let mut want = if can_move { actions.move_axis } else { Vec2::ZERO };
            if battle.turn.move_left <= 0.0 {
                want.y = 0.0;
            }
            if want != drive.sent {
                drive.sent = want;
                queue.push(player, Command::Drive { throttle: want.y, steer: want.x });
            }
            if actions.move_axis != Vec2::ZERO && !can_move && actions.move_axis != Vec2::ZERO && time.elapsed_secs() % 2.0 < time.delta_secs() {
                view.toast(if diesel <= 0.0 { "Out of diesel" } else { "This tank cannot move" });
            }
        }
        ControlMode::Aiming => {
            power_rate += actions.move_axis.y;
            let yaw_keys = actions.move_axis.x * 0.5 * time.delta_secs();
            let look = Vec2::new(actions.look.x + yaw_keys, actions.look.y);
            if look != Vec2::ZERO && tank.alive(ComponentKind::Turret) {
                queue.push(player, Command::Aim { yaw: tank.turret_yaw + look.x, pitch: tank.barrel_pitch + look.y });
            }
        }
    }
    if power_rate != 0.0 {
        queue.push(player, Command::SetPower(tank.power + power_rate.clamp(-1.0, 1.0) * 0.35 * time.delta_secs()));
    }
    if actions.fire_tracer {
        queue.push(player, Command::FireTracer);
    }
    if actions.fire && mode == ControlMode::Aiming {
        queue.push(player, Command::Fire);
    } else if actions.fire {
        view.toast("Switch to aiming (Tab) to fire");
    }
    if actions.end_turn {
        queue.push(player, Command::EndTurn);
    }
}

/// Tells the local player why the simulation refused one of their commands.
fn report_rejections(authority: Res<Authority>, events: Res<SimEvents>, mut view: ResMut<LocalView>) {
    let Some(session) = authority.session.as_ref() else { return };
    for (player, command, reason) in &events.rejections {
        if session.player(*player).controller != ControllerKind::Human {
            continue;
        }
        // Continuous inputs are corrected silently.
        if matches!(command, Command::Drive { .. } | Command::Aim { .. } | Command::SetPower(_)) {
            continue;
        }
        view.toast(format!("Not possible: {reason}"));
    }
}
