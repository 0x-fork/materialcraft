use super::{MaterialCraftApp, UiState, harness, save, settle};

/// Saves the window in the default and the Dark theme, to look at the 2D view's panel.
#[test]
#[ignore = "requires an offscreen GPU; run explicitly with --ignored"]
fn view2d_panel() {
    let directory = std::path::PathBuf::from(std::env::var_os("MC_SNAPSHOT_DIR").expect("set MC_SNAPSHOT_DIR"));
    std::fs::create_dir_all(&directory).unwrap();
    for name in ["light", "dark"] {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
        if name == "dark" {
            // Preferences > Dark
            let pro = craft_theme::ThemePair::same(craft_theme::ThemeId::parse("craft.pro").unwrap());
            app.ui.prefs.appearance = craft_theme::AppChoice::new(Some(pro), Some(craft_theme::ModeChoice::Dark), None);
        }
        let mut harness = harness(app, 1500.0, 1100.0);
        settle(&mut harness, 60);
        save(&mut harness, &directory, &format!("view2d-{name}"));
    }
}
