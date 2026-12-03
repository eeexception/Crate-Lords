//! CRATERLORDS desktop application.

use bevy::prelude::*;
use bevy::window::WindowResolution;
use craterlords::{assets_dir, dev::DevPlugin, load_config, ControllersPlugin};
use craterlords_client::ClientPlugin;
use craterlords_sim::SimPlugin;

fn main() {
    let config = load_config();
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window { title: "CRATERLORDS".into(), resolution: WindowResolution::new(1440, 900), ..default() }),
                    ..default()
                })
                .set(AssetPlugin { file_path: assets_dir().to_string_lossy().into_owned(), ..default() }),
        )
        .add_plugins((SimPlugin, ControllersPlugin, ClientPlugin { config: config.clone() }, DevPlugin { config }))
        .run();
}
