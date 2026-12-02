// SPDX-License-Identifier: MIT
//! Link options of the player module: the page puts the game's code module into the exported
//! function table, so it must be exported and growable.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|f| f == "wasm") {
        for arg in ["--export-table", "--growable-table"] {
            println!("cargo:rustc-cdylib-link-arg={arg}");
        }
    }
}
