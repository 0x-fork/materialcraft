mod comment_properties;
mod frame_properties;
mod pin_properties;

use crate::MaterialCraftApp;
use craft_behavior::canvas::CanvasView;
use egui::Ui;
use materialcraft_engine::{
    AnnotationSelection, AnnotationTarget, GraphTarget,
    core::{Comment, Frame, Graph, Pin},
};

pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, selection: AnnotationSelection) {
    show_at(app, ui, GraphTarget::active(&app.session), &app.session.annotation_target.clone(), selection);
}

enum Item<'a> {
    Frame(&'a Frame),
    Comment(&'a Comment),
    Pin(&'a Pin),
}

fn item<'a>(graph: &'a Graph, canvas: &AnnotationTarget, selection: AnnotationSelection) -> Option<Item<'a>> {
    let containers = |items: &'a materialcraft_engine::core::CanvasAnnotations| (&items.frames, &items.comments, &items.pins);
    let (frames, comments, pins) = match canvas {
        AnnotationTarget::Graph => (&graph.frames, &graph.comments, &graph.pins),
        AnnotationTarget::Function { target } => containers(&target.in_graph(graph).ok()?.annotations),
        AnnotationTarget::Pattern { owner } => containers(&crate::properties::pattern_graph(graph, *owner)?.annotations),
    };
    match selection {
        AnnotationSelection::Frame(id) => frames.iter().find(|frame| frame.id == id).map(Item::Frame),
        AnnotationSelection::Comment(id) => comments.iter().find(|comment| comment.id == id).map(Item::Comment),
        AnnotationSelection::Pin(id) => pins.iter().find(|pin| pin.id == id).map(Item::Pin),
    }
}

pub(crate) fn label_at(graph: &Graph, canvas: &AnnotationTarget, selection: AnnotationSelection) -> Option<&'static str> {
    Some(match item(graph, canvas, selection)? {
        Item::Frame(_) => crate::i18n::tr("Frame"),
        Item::Comment(_) => crate::i18n::tr("Comment"),
        Item::Pin(_) => crate::i18n::tr("Navigation Pin"),
    })
}

pub(crate) fn show_at(app: &mut MaterialCraftApp, ui: &mut Ui, graph: GraphTarget, canvas: &AnnotationTarget, selection: AnnotationSelection) {
    let editable = graph == GraphTarget::active(&app.session) && canvas == &app.graph.annotation_target;
    let Some(item) = graph.get(&app.session).ok().and_then(|g| item(g, canvas, selection)) else { return };
    if !editable {
        ui.disable();
    }
    match item {
        Item::Frame(frame) => {
            let frame = frame.clone();
            frame_properties::show(app, ui, &frame);
        }
        Item::Comment(comment) => {
            let comment = comment.clone();
            comment_properties::show(app, ui, &comment);
        }
        Item::Pin(pin) => {
            let pin = pin.clone();
            pin_properties::show(app, ui, &pin);
        }
    }
}

/// Resolve the destination before an editor is temporarily borrowed for drawing.
pub(crate) fn target(app: &MaterialCraftApp) -> materialcraft_engine::AnnotationTarget {
    use materialcraft_engine::{AnnotationTarget, FunctionGraphTarget};
    if let Some(target) = app.function_editor.as_ref().and_then(|editor| editor.command_target()) {
        return match target {
            FunctionGraphTarget::Graph => AnnotationTarget::Graph,
            target => AnnotationTarget::Function { target },
        };
    }
    if crate::pattern::active(app)
        && let Some(editor) = &app.pattern_editor
    {
        return AnnotationTarget::Pattern { owner: editor.node };
    }
    AnnotationTarget::Graph
}

pub(crate) fn activate(app: &mut MaterialCraftApp, target: materialcraft_engine::AnnotationTarget) {
    if app.graph.annotation_target != target {
        app.session.annotation_selection = None;
        // Also closes the search, which adds to the editor it opened over; the canvas calls this every pass, so only a
        // change of editor closes it.
        app.graph.cancel_drag();
    }
    app.graph.annotation_target = target;
}

/// Sets the active editor's live view: the Function or FX-Map editor's own, else the material graph's saved camera.
pub(crate) fn set_camera(app: &mut MaterialCraftApp, view: CanvasView) {
    if let Some(editor) = &mut app.function_editor {
        editor.view = view;
    } else if let Some(editor) = &mut app.pattern_editor {
        editor.view = view;
    } else {
        app.ui.graph_camera = crate::state::GraphCamera::from_view(&view);
    }
}

/// Read the active editor's live view without replacing the parent graph's saved camera.
pub(crate) fn camera(app: &MaterialCraftApp) -> CanvasView {
    if let Some(editor) = &app.function_editor {
        editor.view
    } else if let Some(editor) = &app.pattern_editor {
        editor.view
    } else {
        app.ui.graph_camera.view(app.graph.view)
    }
}
