//! Edit ▸ Preferences: pages listed down the left side, and OK, Cancel and Apply. Changes show as
//! they are made; Cancel (or closing the window) goes back to the preferences as they were when
//! the window opened or Apply was last pressed

mod general_page;
mod graph_page;
mod library_page;
mod preference_action;
mod preferences_page;
mod preferences_state;
mod projects_page;
mod shortcuts_page;
mod view3d_page;

use egui::{RichText, Ui, vec2};
use preference_action::PreferenceAction;

pub use preferences_page::PreferencesPage;
pub use preferences_state::PreferencesState;

use crate::MaterialCraftApp;
use crate::i18n::tr;
use crate::theme::Tokens;

const WINDOW_SIZE: egui::Vec2 = vec2(900.0, 620.0);
const PAGE_LIST_WIDTH: f32 = 150.0;
const PAGE_ROW_HEIGHT: f32 = 36.0;
const BUTTON_WIDTH: f32 = 110.0;
const BUTTON_BAR_HEIGHT: f32 = 40.0;

/// A section heading of a page, in capitals like the reference layout
pub(super) fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(tr(title).to_uppercase()).size(13.0).strong().color(Tokens::get(ui.ctx()).text_strong));
    ui.add_space(2.0);
}

/// A labelled whole-number field with a unit after it. Returns true when it changed
pub(super) fn number_row<T: egui::emath::Numeric>(ui: &mut Ui, label: &str, value: &mut T, range: std::ops::RangeInclusive<T>, unit: &str) -> bool {
    ui.horizontal(|ui| {
        let caption = ui.label(tr(label));
        let changed = ui.add(egui::DragValue::new(value).range(range).speed(0.2)).labelled_by(caption.id).changed();
        ui.label(tr(unit));
        changed
    })
    .inner
}

pub fn show(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    if app.ui.preferences.applied.is_none() {
        app.ui.preferences.applied = Some(app.ui.prefs.clone());
    }

    // The AI Agents page: on the desktop (with the suite's `AI-MCP` flag the launcher's view, without it Let AI agents use this window,
    // Allow Agent Control and Control Port)
    if app.ui.preferences.page == PreferencesPage::Agents && !agents_page_shown(app) {
        app.ui.preferences.page = PreferencesPage::General;
    }

    let size = crate::windows::dialog_size(ctx, WINDOW_SIZE);
    let mut open = true;
    let mut choice = None;
    let mut rebuild_previews = false;
    crate::windows::modal(ctx, "prefs", tr("Preferences"), &mut open, size, |ui| {
        ui.set_min_size(size);
        let whole = ui.available_rect_before_wrap();
        let bar_top = whole.bottom() - BUTTON_BAR_HEIGHT;
        let list = egui::Rect::from_min_max(whole.min, egui::pos2(whole.left() + PAGE_LIST_WIDTH.min(size.x * 0.35), bar_top));
        let page = egui::Rect::from_min_max(egui::pos2(list.right() + 16.0, whole.top()), egui::pos2(whole.right(), bar_top));

        page_list(app, &mut ui.new_child(egui::UiBuilder::new().max_rect(list)));

        let mut page_ui = ui.new_child(egui::UiBuilder::new().max_rect(page));
        egui::ScrollArea::both().id_salt("preferences-page").auto_shrink([false, false]).show(&mut page_ui, |ui| {
            ui.set_min_width((page.width() - 12.0).max(0.0));
            match app.ui.preferences.page {
                PreferencesPage::General => general_page::show(app, ui),
                PreferencesPage::Projects => projects_page::show(app, ui),
                PreferencesPage::Graph => graph_page::show(app, ui),
                PreferencesPage::View3d => view3d_page::show(app, ui),
                PreferencesPage::Library => rebuild_previews = library_page::show(app, ui),
                PreferencesPage::Shortcuts => shortcuts_page::show(app, ui),
                PreferencesPage::Agents => agents_page(app, ui),
            }
        });

        let bar = egui::Rect::from_min_max(egui::pos2(whole.left(), bar_top), whole.max);
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::right_to_left(egui::Align::Center)));
        for (label, pressed) in [("Apply", PreferenceAction::Apply), ("Cancel", PreferenceAction::Cancel), ("OK", PreferenceAction::Ok)] {
            let button = if pressed == PreferenceAction::Ok { crate::widgets::primary_button(&bar_ui, tr(label)) } else { egui::Button::new(tr(label)) };
            if bar_ui.add_sized([BUTTON_WIDTH.min(bar.width() / 3.0 - 4.0), 28.0], button).clicked() {
                choice = Some(pressed);
            }
        }

        ui.advance_cursor_after_rect(whole);
    });

    if rebuild_previews {
        app.run("library.cache.clear", serde_json::json!({}));
    }

    // Closing the window is Cancel
    let choice = if open { choice } else { Some(PreferenceAction::Cancel) };
    match choice {
        Some(PreferenceAction::Apply) => {
            // A failed agent-settings save keeps its edits on the AI Agents page; the other pages apply as before
            apply_agent_settings(app);
            app.ui.preferences.applied = Some(app.ui.prefs.clone());
        }
        Some(PreferenceAction::Cancel) => {
            if let Some(applied) = app.ui.preferences.applied.take() {
                app.ui.prefs = applied;
            }
            close(app);
        }
        // A save that failed keeps the window open with the person's edits, to try again
        Some(PreferenceAction::Ok) if apply_agent_settings(app) => close(app),
        Some(PreferenceAction::Ok) => {}
        None => {}
    }
    app.apply_prefs();
}

fn close(app: &mut MaterialCraftApp) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(agents) = app.agents.as_mut() {
        agents.discard_draft();
    }
    app.ui.windows.preferences = false;
    app.ui.preferences.applied = None;
    app.ui.preferences.capturing = None;
}

/// The pages down the left side; the chosen one is highlighted
fn page_list(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let tokens = Tokens::get(ui.ctx());
    ui.painter().rect_filled(ui.max_rect(), 0.0, tokens.row);

    for page in PreferencesPage::ALL.into_iter().chain(agents_page_shown(app).then_some(PreferencesPage::Agents)) {
        let chosen = app.ui.preferences.page == page;
        let label = RichText::new(tr(page.label()).to_uppercase()).size(14.0).color(if chosen { tokens.text_strong } else { tokens.text });
        let button = egui::Button::selectable(chosen, label).frame_when_inactive(false);
        let row = ui
            .allocate_ui_with_layout(
                vec2(ui.available_width(), PAGE_ROW_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center).with_main_justify(true).with_main_align(egui::Align::LEFT),
                |ui| ui.add(button),
            )
            .inner;
        crate::widgets::name(&row, egui::Role::Tab, page.label());
        if row.clicked() {
            app.ui.preferences.page = page;
            app.ui.preferences.capturing = None;
        }
    }
}

/// Whether Preferences shows the AI Agents page: on the desktop, wherever the window keeps agent settings
#[cfg(not(target_arch = "wasm32"))]
fn agents_page_shown(app: &MaterialCraftApp) -> bool {
    app.agents.is_some()
}

#[cfg(target_arch = "wasm32")]
fn agents_page_shown(_: &MaterialCraftApp) -> bool {
    false
}

/// The AI Agents page: the shared page over the agent settings (with the suite's `AI-MCP` flag the launcher's switch,
/// the control port, the agent folders and what happens while MaterialCraft is closed; without it Let AI agents use this window,
/// Allow Agent Control and the control port)
#[cfg(not(target_arch = "wasm32"))]
fn agents_page(app: &mut MaterialCraftApp, ui: &mut Ui) {
    if let Some(agents) = app.agents.as_mut() {
        agents.page(ui);
    }
}

#[cfg(target_arch = "wasm32")]
fn agents_page(_: &mut MaterialCraftApp, _: &mut Ui) {}

/// Apply or OK: the agent settings saved where `materialcraft-cli mcp` reads them and applied to the agent link; false
/// when they were not saved. Only the person changes them: while an agent drives the window (its clicks may have
/// reached this button) nothing is saved, and a window started with `--control` (whose client may click it too) never
/// changes Let AI agents use this window, so no client grants itself agent access that outlives its run. Either way the settings
/// in use stay, the edits stay on the page and the window stays open, so the person can press it again; a toast says
/// why.
#[cfg(not(target_arch = "wasm32"))]
fn apply_agent_settings(app: &mut MaterialCraftApp) -> bool {
    let driven = app.agent_driven();
    let Some(agents) = app.agents.as_mut() else { return true };
    let Some(next) = agents.edited() else { return true };
    if driven {
        let why = tr("an AI agent is using the window; press the button again once it has finished");
        app.toast(format!("{}: {why}", tr("The AI agent settings were not saved")), true);
        return false;
    }
    if agents.launched_with_control_flag() && next.connect_agents != agents.settings().connect_agents {
        let why = tr("MaterialCraft was started with --control; start it normally to change Let AI agents use this window");
        app.toast(format!("{}: {why}", tr("The AI agent settings were not saved")), true);
        return false;
    }
    match agents.set(next) {
        Ok(()) => true,
        Err(error) => {
            app.toast(format!("{}: {error}", tr("The AI agent settings were not saved")), true);
            false
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn apply_agent_settings(_: &mut MaterialCraftApp) -> bool {
    true
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use craft_automation::agents::AgentSwitch;
    use materialcraft_automation::agents::{AgentPrefs, read_settings, write_settings};

    fn app_with_agents(dir: &std::path::Path, control: bool) -> MaterialCraftApp {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), crate::UiState::default());
        let save_dir = dir.to_path_buf();
        let save: crate::agents::SaveFn = Box::new(move |settings| write_settings(&save_dir, settings));
        let agents =
            crate::agents::Agents::new(Some(dir.to_path_buf()), "MaterialCraft test".into(), AgentSwitch::fixed(false, false), AgentPrefs::default(), save);
        app.agents = Some(if control { agents.launched_with_control(7) } else { agents });
        app
    }

    /// Ticks Let AI agents use this window on the AI Agents page and presses Apply.
    fn tick_allow_and_apply(app: &mut MaterialCraftApp) -> bool {
        let Some(agents) = app.agents.as_mut() else { return false };
        let mut shown = agents.settings().clone();
        shown.connect_agents = true;
        agents.stage_page(&shown);
        apply_agent_settings(app)
    }

    /// An agent can't grant itself access: Let AI agents use this window ticked and applied by an agent's
    /// request (or the input it queued), or by a `--control` client, is not saved and stays off; the
    /// person's own Apply turns it on.
    #[test]
    fn only_the_person_gives_agents_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();

        let mut agent = app_with_agents(dir, false);
        agent.agent_request = true;
        assert!(!tick_allow_and_apply(&mut agent), "an agent's request saved its own consent");
        agent.agent_request = false;
        agent.agent_input = true;
        assert!(!tick_allow_and_apply(&mut agent), "an agent's queued clicks saved its own consent");
        assert!(!agent.agents.as_ref().unwrap().settings().connect_agents);

        let mut control = app_with_agents(dir, true);
        assert!(!tick_allow_and_apply(&mut control), "a --control client saved agent consent");
        assert!(!control.agents.as_ref().unwrap().settings().connect_agents);
        assert!(!read_settings(dir).connect_agents, "the consent reached the settings file");

        let mut person = app_with_agents(dir, false);
        assert!(tick_allow_and_apply(&mut person));
        assert!(person.agents.as_ref().unwrap().settings().connect_agents);
        assert!(read_settings(dir).connect_agents, "the person's choice is saved where the CLI reads it");
    }
}
