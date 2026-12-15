//! Interfaz grafica. Sin ventana de consola.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    winlite::gui::run();
}
