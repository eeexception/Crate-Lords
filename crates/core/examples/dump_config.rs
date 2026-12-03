//! Prints the built-in default configuration in the format of `assets/config/game.ron`.
//!
//! Usage: cargo run -p craterlords_core --example dump_config > assets/config/game.ron

fn main() {
    println!("// CRATERLORDS game configuration. Every value here overrides the built-in default;");
    println!("// anything you delete falls back to it. Regenerate with:");
    println!("//   cargo run -p craterlords_core --example dump_config > assets/config/game.ron");
    println!("{}", craterlords_core::config::GameConfig::default().to_ron());
}
