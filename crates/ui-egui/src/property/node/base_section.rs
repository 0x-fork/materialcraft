use super::{base_params, inherits_image_size, marked, section, tr};
use crate::MaterialCraftApp;
use egui::Ui;

/// Base controls can be replayed while the pointer edits a node-specific parameter.
#[derive(craft_ui::contract::MemoProps)]
struct BaseSection<'a> {
    target: (u64, usize, u64),
    authored: u64,
    unsaved: [bool; 6],
    linked: Option<bool>,
    input_size: bool,
    inherited: Option<(u8, i32, [bool; 2])>,
    driven: Option<(u64, bool, Option<u64>)>,
    language: String,
    live_edit: Option<u64>,
    #[memo_props(covered_by = "authored", reason = "only the node's base parameters and input-size inheritance are shown")]
    node: &'a materialcraft_engine::core::Node,
    #[memo_props(covered_by = "driven", reason = "the other inputs are the saved marks, link, inherited fields, language and scripted requests above")]
    app: &'a mut MaterialCraftApp,
}

pub(super) fn base_section(app: &mut MaterialCraftApp, ui: &mut Ui, node: &materialcraft_engine::core::Node, unsaved: [bool; 6]) {
    let target = (app.session.document_id, app.session.graph, node.id.0);
    let key = (materialcraft_engine::GraphTarget::active(&app.session), node.id);

    // A function-driven row also reads graph bindings and the latest successful evaluation
    let result = app.session.cooked.nodes.get(&node.id);
    let driven = (!node.base.functions.is_empty())
        .then(|| (app.session.revision(), crate::cook::preview_ready(app), result.filter(|r| r.error.is_none()).map(|r| r.key)));
    let controls = app.node_controls.entry(key).or_default();
    let authored = if let Some((revision, _, _)) = driven {
        revision
    } else {
        let (base, version) = controls.base.get_or_insert_with(|| (node.base.clone(), app.session.revision()));
        if *base != node.base {
            base.clone_from(&node.base);
            *version = version.wrapping_add(1);
        }

        *version
    };
    let view = BaseSection {
        target,
        authored,
        unsaved,
        driven,
        linked: controls.linked,
        input_size: node.base.size_mode == materialcraft_engine::core::SizeMode::RelativeToInput && inherits_image_size(app, node),
        inherited: result.map(|r| (r.base.format as u8, r.base.pixel_ratio, r.base.tiling)),
        language: app.ui.prefs.language.clone(),
        live_edit: (app.hooks.parameter_menu.is_some() || app.pending_text.is_some()).then(|| ui.ctx().cumulative_pass_nr()),
        node,
        app,
    };
    craft_ui::contract::MemoView::new("base-properties", view, |view, ui| {
        let title = marked(tr("Base parameters"), view.unsaved.contains(&true));
        section(ui, "base", &title, |ui| base_params(view.app, ui, view.node));
    })
    .shown_out_of_view()
    .show(ui);
}
