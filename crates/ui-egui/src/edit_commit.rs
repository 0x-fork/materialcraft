//! Maps a control's edit events onto the commands and undo groups they run.

use craft_behavior::value::{EditEvent, EditEvents, Mixed};

use crate::MaterialCraftApp;

/// Runs `command` for each event in order, closing the undo group as the event says, and returns the result of
/// the last command it ran. `Begin` closes the open group; `Update` runs the command; `Commit` runs it, then
/// closes the group; `Cancel` rolls back the gesture's merged edit, or without one runs the command with the prior
/// value, then closes the group; `Set` closes the group, runs the command, and closes it again.
pub(crate) fn send<T>(
    app: &mut MaterialCraftApp,
    events: &EditEvents<T>,
    command: &str,
    params: impl Fn(&T) -> serde_json::Value,
) -> Option<serde_json::Value> {
    let mut last = None;
    for event in events.iter() {
        match event {
            EditEvent::Begin { .. } => app.session.finish_edit(),
            EditEvent::Update { value, .. } => last = app.run(command, params(value)),
            EditEvent::Commit { after, .. } => {
                last = app.run(command, params(after));
                app.session.finish_edit();
            }
            EditEvent::Cancel { before, .. } => {
                // Setting the old value back cannot undo all a drag did (a seed drag also clears the seed function)
                if !app.session.cancel_edit()
                    && let Some(Mixed::Same(before)) = before
                {
                    last = app.run(command, params(before));
                }
                app.session.finish_edit();
            }
            EditEvent::Set { after, .. } => last = run_alone(app, command, params(after)),
            _ => {}
        }
    }
    last
}

/// Text typed into a [`commit_only`] field and not committed yet, with the command and parameters that commit it to the
/// field's own target. [`flush_pending_text`] commits it when the field is gone (another target is inspected) or before
/// the app closes or an agent saves, so typed text is never dropped.
pub(crate) struct PendingText {
    command: &'static str,
    text: String,
    params: serde_json::Value,
    /// The field was drawn since the last frame's check.
    drawn: bool,
}

/// Runs the command for `Commit` and `Set` only (graph and folder attributes) and returns the last command's
/// result. Typed text (`Update`) is held at `app.pending_text` until the field commits or cancels it.
pub(crate) fn commit_only(
    app: &mut MaterialCraftApp,
    events: &EditEvents<String>,
    command: &'static str,
    params: impl Fn(&String) -> serde_json::Value,
) -> Option<serde_json::Value> {
    // The held text is this field's when it gives the same command the same parameters.
    let mine = |app: &MaterialCraftApp| app.pending_text.as_ref().is_some_and(|held| held.command == command && params(&held.text) == held.params);
    if mine(app)
        && let Some(held) = &mut app.pending_text
    {
        held.drawn = true;
    }
    let mut last = None;
    for event in events.iter() {
        match event {
            EditEvent::Update { value, .. } => {
                if !mine(app) {
                    flush_pending_text(app);
                }
                app.pending_text = Some(PendingText { command, text: value.clone(), params: params(value), drawn: true });
            }
            EditEvent::Commit { after, .. } | EditEvent::Set { after, .. } => {
                if mine(app) {
                    app.pending_text = None;
                }
                last = run_alone(app, command, params(after));
            }
            EditEvent::Cancel { .. } if mine(app) => app.pending_text = None,
            _ => {}
        }
    }
    last
}

/// Commits the held text of a [`commit_only`] field to the target it was typed for.
pub(crate) fn flush_pending_text(app: &mut MaterialCraftApp) -> Option<serde_json::Value> {
    let held = app.pending_text.take()?;
    run_alone(app, held.command, held.params)
}

/// Once per frame: commits held text whose field was not drawn since the last check, and keeps frames coming while
/// text is held so a field that goes away is noticed.
pub(crate) fn step_pending_text(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    match &mut app.pending_text {
        Some(held) if held.drawn => {
            held.drawn = false;
            ctx.request_repaint();
        }
        Some(_) => {
            flush_pending_text(app);
        }
        None => {}
    }
}

/// Runs `command` as an undo step of its own.
fn run_alone(app: &mut MaterialCraftApp, command: &str, params: serde_json::Value) -> Option<serde_json::Value> {
    app.session.finish_edit();
    let result = app.run(command, params);
    app.session.finish_edit();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_behavior::value::GestureId;
    use serde_json::json;

    #[test]
    fn an_agent_save_holds_the_attribute_the_person_is_typing() {
        let folder = tempfile::tempdir().unwrap();
        let mut folders = craft_control::agents::AgentFolders::default();
        folders.write = Some(folder.path().to_path_buf());
        let scope = crate::agents::AgentScope::new(folders, None).unwrap();
        let ctx = egui::Context::default();
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), crate::UiState::default());
        let target = materialcraft_engine::GraphTarget::active(&app.session);
        let params = |text: &String| json!({"document": target.document, "graph": target.graph, "description": text});
        let typed = "typed-but-not-committed".to_string();
        let gesture = GestureId::new(1);
        let mut events = EditEvents::new();
        events.push(EditEvent::begin(gesture, Mixed::Same(String::new()), "Description".into(), None));
        events.push(EditEvent::update(gesture, typed.clone()));
        assert!(commit_only(&mut app, &events, "graph.attributes", params).is_none());
        assert_ne!(target.get(&app.session).unwrap().attributes.description, typed, "the draft is not committed yet");

        let saved = crate::control::handle_agent(&mut app, &ctx, "package.save", &json!({"path": "drafted.sbs"}), &scope);
        assert_eq!(saved["ok"], true, "{saved}");
        let file = std::fs::read_to_string(folder.path().join("drafted.sbs")).unwrap();
        assert!(file.contains(&typed), "the agent saved the description without what was typed");
    }

    #[test]
    fn cancelling_a_seed_drag_restores_the_seed_function_and_the_unmodified_package() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
        app.session.pkg.graphs[0].seed_function = Some(materialcraft_engine::core::FunctionGraph::default());
        app.session.modified = false;
        let target = materialcraft_engine::GraphTarget::active(&app.session);
        let gesture = GestureId::new(3);
        let mut events = EditEvents::new();
        events.push(EditEvent::begin(gesture, Mixed::Same(0.0), "Random seed".into(), None));
        events.push(EditEvent::update(gesture, 5.0));
        events.push(EditEvent::cancel(gesture, craft_behavior::value::CancelReason::Escape, Some(Mixed::Same(0.0))));
        let _ = send(&mut app, &events, "graph.seed", |value: &f64| json!({"document": target.document, "graph": target.graph, "seed": value.round() as i64}));

        let graph = &app.session.pkg.graphs[0];
        assert!(graph.seed_function.is_some(), "Cancel left the seed function cleared");
        assert!(!app.session.modified, "Cancel left the package modified");
    }
}
