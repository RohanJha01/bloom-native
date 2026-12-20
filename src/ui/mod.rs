//! Native Win32 UI surfaces: Dynamic Island notch, Settings window, Edge HUDs, Rounded Corners, and Desktop Widgets.

pub mod corners;
pub mod desktop_widgets;
pub mod hud_overlay;
pub mod island_ui;
pub mod island_window;
pub mod settings_window;

pub fn run() -> Result<(), String> {
    island_window::run_island_window()
}
