//! Pointer shortcuts and navigation shared by the graph canvases and the material views.

mod drag;
mod gesture;
mod press;

pub(crate) use drag::Drag;
use gesture::Gesture;
pub(crate) use press::Press;

use craft_ui::canvas::{NavigationOptions, WheelScheme, pan};
use egui::{Event, PointerButton, Pos2, RawInput, Rect, Vec2};

use crate::MaterialCraftApp;
use crate::docking::Panel;
use crate::gesture::{Button, Pointer};
use crate::shell::modality::Modality;
use crate::state::{GraphCamera, ImageCamera};
use craft_keymap::{Key, Mods, Platform};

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

fn start(app: &MaterialCraftApp, pos: Pos2, input: Pointer, platform: Platform) -> Option<Drag> {
    // Pointer motion and button down can arrive together, before hover has updated
    let dock = &app.ui.dock;
    let graph = crate::annotation::camera(app).rect;
    let image = app.view2d.viewport;
    let on_graph = graph.contains(pos) && dock.is_shown(Panel::Graph);
    let on_image = image.contains(pos) && dock.is_shown(Panel::View2d);
    let (area, pan) = if on_graph && (!on_image || dock.hovered == Some(Panel::Graph)) {
        (graph, Gesture::PanGraph)
    } else if on_image {
        (image, Gesture::PanImage)
    } else {
        return None;
    };
    let active = |action: crate::gesture::Gesture| action.matches(&app.ui.prefs, platform, input);
    use crate::gesture::Gesture::{FastZoom, Pan, Zoom};
    let gesture = if active(Pan) {
        pan
    } else if active(Zoom) {
        Gesture::Zoom { fast: false }
    } else if active(FastZoom) {
        Gesture::Zoom { fast: true }
    } else {
        return None;
    };
    Some(Drag { last: pos, area, gesture, button: input.button })
}

fn panel_at(app: &MaterialCraftApp, pos: Pos2) -> Option<Panel> {
    let dock = &app.ui.dock;
    if dock.is_shown(Panel::Graph) && crate::annotation::camera(app).rect.contains(pos) {
        Some(Panel::Graph)
    } else if dock.is_shown(Panel::View2d) && app.view2d.viewport.contains(pos) {
        Some(Panel::View2d)
    } else if dock.is_shown(Panel::View3d) && app.view3d.viewport.is_some_and(|rect| rect.contains(pos)) {
        Some(Panel::View3d)
    } else {
        dock.hovered.filter(|p| *p == Panel::Explorer)
    }
}

fn graph_button(app: &mut MaterialCraftApp, input: Pointer, platform: Platform, modifiers: &mut egui::Modifiers) -> bool {
    use crate::gesture::Gesture as Action;
    let active = |action: Action| action.matches(&app.ui.prefs, platform, input);
    let remapped = Action::GRAPH.iter().any(|action| active(*action));
    if input.button == Button::Left || remapped {
        app.pointer_press.input = Some(input);
        if app.ui.prefs.gestures.contains_key(&Action::Toggle) {
            let toggle = active(Action::Toggle);
            modifiers.command = toggle;
            if platform.is_mac() {
                modifiers.mac_cmd = toggle;
            } else {
                modifiers.ctrl = toggle;
            }
        }
    }
    remapped
}

pub(crate) fn route(app: &mut MaterialCraftApp, ctx: &egui::Context, raw: &mut RawInput) {
    if app.navigation_drag.is_none()
        && !raw.events.iter().any(|event| {
            matches!(
                event,
                Event::PointerButton { .. }
                    | Event::WindowFocused(false)
                    | Event::Zoom(_)
                    | Event::MouseWheel { source: egui::MouseWheelSource::Trackpad | egui::MouseWheelSource::Momentum, .. }
            )
        })
    {
        return;
    }

    let blocked = Modality::capture(app, ctx).is_blocked();
    let platform = craft_ui::runtime::windows::os_of(ctx);
    let mut held = ctx.input(|input| input.keys_down.clone());
    let mut pointer = ctx.input(|input| input.pointer.hover_pos());
    for event in &mut raw.events {
        match event {
            Event::Key { key, pressed, .. } => {
                if *pressed {
                    held.insert(*key);
                } else {
                    held.remove(key);
                }
            }
            Event::PointerButton { button, pos, pressed, modifiers } => {
                let Some(physical) = Button::from_egui(*button) else { continue };
                if !*pressed {
                    if app.navigation_drag.as_ref().is_some_and(|drag| drag.button == physical) {
                        app.navigation_drag = None;
                        *event = Event::PointerMoved(*pos);
                    } else if let Some((original, consumed)) = app.pointer_press.capture
                        && original == physical
                    {
                        app.pointer_press.capture = None;
                        if consumed {
                            *event = Event::PointerMoved(*pos);
                        } else {
                            *button = PointerButton::Primary;
                        }
                    }
                    continue;
                }
                if blocked {
                    continue;
                }
                let Some(panel) = panel_at(app, *pos) else { continue };
                let key = held.iter().find_map(|key| Key::from_egui(*key));
                let mut input = Pointer { button: physical, key, mods: Mods::from_egui(modifiers, platform) };
                if input.key.is_some()
                    && (held.len() != 1
                        || !app
                            .ui
                            .prefs
                            .gestures
                            .values()
                            .chain(app.ui.prefs.pointer_shortcuts.values())
                            .flatten()
                            .any(|binding| binding.matches(input, platform)))
                {
                    input.key = None;
                }
                if crate::commands::pointer_shortcut(app, ctx, panel, input, platform) {
                    app.pointer_press.capture = Some((physical, true));
                    *event = Event::PointerMoved(*pos);
                } else if panel == Panel::View3d {
                    app.pointer_press.input = Some(input);
                } else if matches!(panel, Panel::Graph | Panel::View2d) {
                    // Unmodified middle drags stay on the shared canvas when still bound
                    let middle = physical == Button::Middle;
                    if middle && crate::gesture::Gesture::Pan.matches(&app.ui.prefs, platform, input) && input.mods.is_none() && input.key.is_none() {
                        continue;
                    }
                    if let Some(drag) = start(app, *pos, input, platform) {
                        app.navigation_drag = Some(drag);
                        *event = Event::PointerMoved(*pos);
                    } else if panel == Panel::Graph && graph_button(app, input, platform, modifiers) && physical != Button::Left {
                        app.pointer_press.capture = Some((physical, false));
                        *button = PointerButton::Primary;
                    } else if middle {
                        app.pointer_press.capture = Some((physical, true));
                        *event = Event::PointerMoved(*pos);
                    }
                }
            }
            Event::Zoom(_) | Event::MouseWheel { source: egui::MouseWheelSource::Trackpad | egui::MouseWheelSource::Momentum, .. } if !blocked => {
                if let Some(pos) = pointer
                    && panel_at(app, pos) == Some(Panel::Graph)
                {
                    use crate::gesture::Gesture::{Pan, Zoom};
                    let (action, button) = if matches!(event, Event::Zoom(_)) { (Zoom, Button::Pinch) } else { (Pan, Button::Scroll) };
                    if !action.matches(&app.ui.prefs, platform, Pointer::plain(button)) {
                        *event = Event::PointerMoved(pos);
                    }
                }
            }
            Event::PointerMoved(pos) if !blocked => {
                pointer = Some(*pos);
                let Some(drag) = &mut app.navigation_drag else { continue };
                let delta = *pos - drag.last;
                if delta == Vec2::ZERO {
                    continue;
                }
                drag.last = *pos;
                let area = drag.area;
                match drag.gesture {
                    Gesture::PanGraph => pan_graph(app, area, delta),
                    Gesture::PanImage => {
                        let Some(mut view) = crate::view2d::current_view(app, area) else { continue };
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
            Event::WindowFocused(false) | Event::PointerGone => {
                app.navigation_drag = None;
                app.pointer_press = Press::default();
            }
            _ => {}
        }
    }
}
