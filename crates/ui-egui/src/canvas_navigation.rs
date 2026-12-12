//! Navigation shared by every graph canvas, plus modified right drags on the graph and 2D view.

use craft_ui::canvas::{NavigationOptions, WheelScheme, pan};
use egui::{Event, PointerButton, Pos2, RawInput, Rect, Vec2};

use crate::MaterialCraftApp;
use crate::docking::Panel;
use crate::shell::modality::Modality;
use crate::state::{GraphCamera, ImageCamera};

/// macOS identifies trackpad motion and its momentum separately from physical wheels.
/// Keep both axes of finger movement and let the canvas handle pinch and wheel zoom.
/// The source matters even when a mouse driver sends fine-grained motion in points.
pub(crate) fn graph_navigation(ctx: &egui::Context, invert_zoom: bool) -> NavigationOptions {
    let mut options = NavigationOptions::default();
    let scroll = ctx.input(|input| matches!(input.scroll_source(), Some(egui::MouseWheelSource::Trackpad | egui::MouseWheelSource::Momentum)));
    options.wheel = if scroll { WheelScheme::Scroll } else { WheelScheme::Zoom };
    options.pinch_zooms = true;
    options.invert_wheel_zoom = invert_zoom;
    options
}

/// Consume both button events so releasing the modifier early cannot open the context menu.
pub(crate) struct Drag {
    last: Pos2,
    area: Rect,
    gesture: Gesture,
}

enum Gesture {
    PanGraph,
    PanImage,
    Zoom { fast: bool },
}

fn pan_graph(app: &mut MaterialCraftApp, area: Rect, delta: Vec2) {
    if let Some(editor) = &mut app.function_editor {
        pan(&mut editor.view, delta);
    } else if let Some(editor) = &mut app.pattern_editor {
        pan(&mut editor.view, delta);
    } else {
        let mut view = app.ui.graph_camera.view(area);
        pan(&mut view, delta);
        app.ui.graph_camera = GraphCamera::from_view(&view);
    }
}

fn start(app: &MaterialCraftApp, pos: Pos2, modifiers: egui::Modifiers) -> Option<Drag> {
    let (area, pan) = match app.ui.dock.hovered? {
        Panel::Graph => {
            let area = match (&app.function_editor, &app.pattern_editor) {
                (Some(editor), _) => editor.view.rect,
                (_, Some(editor)) => editor.view.rect,
                _ => app.graph.view,
            };
            (area, Gesture::PanGraph)
        }
        Panel::View2d => (app.view2d.viewport, Gesture::PanImage),
        _ => return None,
    };
    let gesture = if modifiers.command { pan } else { Gesture::Zoom { fast: modifiers.shift } };
    area.contains(pos).then_some(Drag { last: pos, area, gesture })
}

pub(crate) fn route(app: &mut MaterialCraftApp, ctx: &egui::Context, raw: &mut RawInput) {
    if app.navigation_drag.is_none()
        && !raw.events.iter().any(|event| {
            matches!(event,
        Event::PointerButton { button: PointerButton::Secondary, pressed: true, modifiers, .. } if modifiers.command || modifiers.alt)
        })
    {
        return;
    }

    let blocked = Modality::capture(app, ctx).is_blocked();
    for event in &mut raw.events {
        match event {
            Event::PointerButton { button: PointerButton::Secondary, pos, pressed, modifiers } => {
                if *pressed && !blocked && (modifiers.command || modifiers.alt) {
                    app.navigation_drag = start(app, *pos, *modifiers);
                }
                if app.navigation_drag.is_some() {
                    if !*pressed {
                        app.navigation_drag = None;
                    }
                    *event = Event::PointerMoved(*pos);
                }
            }
            Event::PointerMoved(pos) if !blocked => {
                let Some(drag) = &mut app.navigation_drag else { continue };
                let delta = *pos - drag.last;
                drag.last = *pos;
                let area = drag.area;
                match drag.gesture {
                    Gesture::PanGraph => pan_graph(app, area, delta),
                    Gesture::PanImage => {
                        let mut view = app.ui.image_camera.view(area);
                        pan(&mut view, delta);
                        app.ui.image_camera = ImageCamera::from_view(&view, false);
                    }
                    Gesture::Zoom { fast } if area.contains(*pos) => {
                        // Use the canvas's wheel zoom and its limits. The pointer stays at the anchor until release.
                        const POINTS_PER_NOTCH: f32 = 24.0;
                        let lines = -delta.y / POINTS_PER_NOTCH * if fast { 3.0 } else { 1.0 };
                        *event = Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Line,
                            delta: egui::vec2(0.0, lines),
                            phase: egui::TouchPhase::Move,
                            modifiers: egui::Modifiers::NONE,
                            source: egui::MouseWheelSource::Wheel,
                        };
                    }
                    Gesture::Zoom { .. } => {}
                }
            }
            Event::WindowFocused(false) | Event::PointerGone => app.navigation_drag = None,
            _ => {}
        }
    }
}
