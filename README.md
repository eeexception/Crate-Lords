# CRATERLORDS

A turn-based 3D voxel artillery game written in Rust with Bevy. Squads of four tanks
fight on procedurally generated, fully destructible battlefields. Tanks have no health
bar: they are made of nine components (hull, armour, turret, barrel, engine, two
tracks, ammunition store, fuel tank) that are damaged and destroyed individually, and
what a tank can still do follows from what it has left.

## Running

    cargo run --release            # the game
    cargo run                      # debug build (slower, quicker to compile)
    cargo test --workspace         # all automated tests, no window needed
    cargo run --bin craterlords-headless -- ffa 42 2   # AI-only session without a window

Requires Rust 1.89 or newer. Dependencies: Bevy 0.18, Avian3D 0.6, bevy_egui 0.39.

## Playing

On the main menu choose a battle format (Duel, Team Battle, Free for All), set each
seat to Human or AI, and adjust the battlefield. Several human seats share the
keyboard and mouse in turn (hot seat).

Before each battle every player buys four tanks and supplies from their budget. Diesel
and ammunition are shared by the player's four tanks.

| Action                     | Movement mode        | Aiming mode                  |
|----------------------------|----------------------|------------------------------|
| Drive / turn               | W S / A D            |                              |
| Look around / aim          | Mouse                | Mouse, arrow keys (precise)  |
| Firing power               | Q / E                | W / S or Q / E               |
| Switch movement and aiming | Tab or right mouse   | Tab or right mouse           |
| Select weapon              | 1 Shell, 2 Mortar    | 1 Shell, 2 Mortar            |
| Tracer (does not end turn) | T                    | T                            |
| Fire                       |                      | Space or left mouse          |
| End turn without firing    | Enter                | Enter                        |
| Zoom                       | Mouse wheel          |                              |
| Menu                       | Esc                  | Esc                          |

Hold Shift for fine adjustments. No trajectory or impact prediction is shown: use
tracers, the wind indicator and your judgement.

## Workspace

| Crate                | Responsibility                                                                 |
|----------------------|--------------------------------------------------------------------------------|
| `craterlords_core`   | Authoritative rules and state. Pure Rust, no engine. Config, voxels, world generation, meshing, tanks and damage, ballistics, wind, turn queue, economy, commands, events, session. |
| `craterlords_sim`    | Headless simulation host. Runs the core session on a fixed 60 Hz step with Avian rigid bodies for tanks and debris, voxel colliders per chunk, suspension and track forces. |
| `craterlords_ai`     | Rule-based AI players. Read the session, emit ordinary commands.               |
| `craterlords_client` | Presentation: terrain and unit rendering, the three cameras, input actions, effects, audio, UI. |
| `craterlords` (app)  | Composition: window, player-controller glue, the headless runner.              |

The boundaries that matter for later online play:

* Everything that changes the game is a `Command` submitted for a `PlayerId` and
  validated by `Session::submit`. Human input, AI, tests (and later network peers,
  replays, campaign scripts) use the same path.
* Everything presentation needs to react to is a `GameEvent`.
* `Session` is one serializable value: a full snapshot. Objects are identified by
  `PlayerId`, `TankId`, `ProjectileId`, `DebrisId`, never by engine entities.
* Projectiles, explosions, damage, wind and all random numbers are computed in the
  core from explicit seeds. Rigid-body motion comes from the physics host and is fed
  back with `Session::apply_physics`; clients never decide outcomes.
* The client reads the session and events and holds no gameplay state.

## Configuration

`assets/config/game.ron` holds every rule and balance value: tank classes, weapons,
world generation, terrain durability, economy and rewards, elimination rule, physics
tuning and AI accuracy. Missing entries fall back to built-in defaults. Regenerate the
file with `cargo run -p craterlords_core --example dump_config > assets/config/game.ron`.

## Assets

Terrain and tanks are drawn with flat vertex colours, so the game needs no textures.
The sounds in `assets/audio` are synthesized placeholders made by
`tools/gen_placeholder_audio.py`; replace any `.wav` with a file of the same name.

## Development helpers

Environment variables read by the desktop app:

* `CRATERLORDS_AUTOSTART=duel|team|ffa[:human]` starts a session immediately (all AI, or a human in seat one).
* `CRATERLORDS_SEED=<n>` sets the battlefield seed for that session.
* `CRATERLORDS_AI_AIM_DELAY=<seconds>` makes AI players hold their aim longer.
* `CRATERLORDS_SCREENSHOTS=<dir>` with `CRATERLORDS_SHOT_TIMES=2,10,30` saves screenshots at those seconds and exits.

## License

CRATERLORDS is licensed under the [GNU General Public License, version 3 only](LICENSE)
(`GPL-3.0-only`).
