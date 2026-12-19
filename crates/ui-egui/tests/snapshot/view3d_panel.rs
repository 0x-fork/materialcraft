use super::{By, MaterialCraftApp, Queryable, UiState, harness, save, settle};
use egui::accesskit::Role;

/// Saves the 3D view's panel tall enough for the whole tool strip and too short for it, with its display menus open.
#[test]
#[ignore = "requires an offscreen GPU; run explicitly with --ignored"]
fn view3d_panel_and_menus() {
    let directory = std::path::PathBuf::from(std::env::var_os("MC_SNAPSHOT_DIR").expect("set MC_SNAPSHOT_DIR"));
    std::fs::create_dir_all(&directory).unwrap();
    for (name, height) in [("tall", 1290.0), ("short", 900.0), ("dark", 1290.0)] {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
        if name == "dark" {
            // Preferences > Dark
            let pro = craft_theme::ThemePair::same(craft_theme::ThemeId::parse("craft.pro").unwrap());
            app.ui.prefs.appearance = craft_theme::AppChoice::new(Some(pro), Some(craft_theme::ModeChoice::Dark), None);
        }
        let mut harness = harness(app, 1500.0, height);
        settle(&mut harness, 60);
        save(&mut harness, &directory, &format!("view3d-{name}"));
        let menus: &[&str] = match name {
            "tall" => &["Diagnostic mode", "Channels shown", "Displacement"],
            "short" => &["Channels shown"],
            _ => &[],
        };
        for label in menus {
            harness.get_all(By::new().role(Role::Button).label(label)).next().unwrap().click();
            settle(&mut harness, 8);
            let prefix = if name == "short" { "view3d-short" } else { "view3d" };
            save(&mut harness, &directory, &format!("{prefix}-{}", label.to_lowercase().replace(' ', "-")));
            harness.key_press(egui::Key::Escape);
            settle(&mut harness, 4);
        }
    }
}
