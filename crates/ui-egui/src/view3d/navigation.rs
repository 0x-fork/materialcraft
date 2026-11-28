//! The pointer and the keys over the 3D view: dragging orbits the camera, the middle button (or
//! Alt, or Ctrl with the right button) pans, the wheel and the right button zoom, Shift turns the
//! environment and Ctrl+Shift (or the Light tool) moves the first point light. A Shift+click, or
//! a click with the Select tool, selects the mesh. The gestures are a [`CanvasTool`]; the keys are
//! command rows run through [`fired`].

use craft_behavior::{CancelReason, PointerButton};
use craft_keymap::Mods;
use craft_ui::canvas::{CanvasTool, ToolAction, ToolContext, ToolPath, ToolPointer};
use craft_ui::primitives::Draw;
use egui::{Pos2, Rect, Vec2};
use materialcraft_engine::View3d;
use materialcraft_engine::geom::view::PointLight;
use materialcraft_render::Settings;
use serde_json::json;

use super::Tool;
use super::sight::Sight;
use crate::MaterialCraftApp;

/// Degrees the camera or a light turns for each point the pointer moves
const ORBIT_SPEED: f32 = 0.4;
/// Degrees the environment turns for each point the pointer moves
const ENVIRONMENT_SPEED: f32 = 0.5;
/// The share of the camera's distance one notch of the wheel takes
const WHEEL_ZOOM: f32 = 0.025;
/// The share of the camera's distance a point of a right-button drag takes
const DRAG_ZOOM: f32 = 0.01;
/// Mesh radii a light moves for each point the pointer moves
const LIGHT_DISTANCE_SPEED: f32 = 0.02;
/// Where the running press has been and whether it moved: a release that never dragged is a click.
#[derive(Clone, Copy, Default)]
pub(super) struct Press {
    pub(super) last: Option<Pos2>,
    pub(super) dragged: bool,
}

/// The 3D view's gestures on the canvas; `area` is where the camera's picture is on screen.
pub(super) struct ViewTool<'a> {
    app: &'a mut MaterialCraftApp,
    ctx: egui::Context,
    area: Rect,
    /// The wheel zoomed the camera this pass.
    pub(super) wheeled: bool,
}

/// The tool for this pass over a canvas whose room is `room`. The press state outlives the pass (a drag spans
/// many), so it lives in `View3dState`.
pub(super) fn tool_for<'a>(app: &'a mut MaterialCraftApp, ctx: &egui::Context, room: Rect) -> ViewTool<'a> {
    let area = super::frame::shown_rect(app, room);
    ViewTool { app, ctx: ctx.clone(), area, wheeled: false }
}


impl CanvasTool for ViewTool<'_> {
    fn takes(&self, button: PointerButton, _mods: Mods) -> bool {
        matches!(button, PointerButton::Primary | PointerButton::Secondary | PointerButton::Middle)
    }

    fn press(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) -> ToolAction {
        self.app.view3d.press = Press { last: Some(pointer.pos), dragged: false };
        ToolAction::Claimed
    }

    fn drag(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) {
        let press = self.app.view3d.press;
        let delta = pointer.pos - press.last.unwrap_or(pointer.pos);
        self.app.view3d.press = Press { last: Some(pointer.pos), dragged: true };

        let mods = pointer.mods;
        let control = mods.cmd || mods.ctrl;
        let on_light = self.app.view3d.tool == Tool::Light || (control && mods.shift);
        let (primary, secondary) = (pointer.button == PointerButton::Primary, pointer.button == PointerButton::Secondary);

        if on_light && primary {
            turn_light(self.app, delta);
        } else if on_light && secondary {
            move_light(self.app, delta);
        } else if pointer.button == PointerButton::Middle || (primary && mods.alt) || (secondary && control) {
            pan(self.app, delta, self.area);
        } else if mods.shift && (primary || secondary) {
            let view = &mut self.app.session.view3d;
            view.env_rotation = (view.env_rotation + delta.x * ENVIRONMENT_SPEED).rem_euclid(360.0);
        } else if primary {
            let view = &mut self.app.session.view3d;
            view.yaw = (view.yaw - delta.x * ORBIT_SPEED).rem_euclid(360.0);
            view.pitch = (view.pitch + delta.y * ORBIT_SPEED).clamp(-89.0, 89.0);
        } else if secondary {
            zoom(&mut self.app.session.view3d, delta.y * DRAG_ZOOM);
        }
    }

    fn release(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) {
        let press = std::mem::take(&mut self.app.view3d.press);
        if press.dragged {
            return;
        }
        if self.app.view3d.tool == Tool::Select || pointer.mods.shift {
            self.app.view3d.selected = hits_mesh(self.app, pointer.pos, self.area);
        } else if pointer.clicks == 2 {
            self.app.run("view.3d.resetCamera", json!({}));
        }
    }

    fn cancel(&mut self, _reason: CancelReason, _cx: &mut ToolContext<'_>) {
        self.app.view3d.press = Press::default();
    }

    fn command_form(&self) -> ToolPath {
        ToolPath::Freehand("the 3D view's camera, lights and selection are set with the view.3d commands")
    }

    fn paint(&self, _draw: &Draw<'_>, _cx: &ToolContext<'_>) {}

    fn wheel(&mut self, wheel: &craft_behavior::Wheel, _pointer: Pos2, _cx: &mut ToolContext<'_>) -> bool {
        let notches = if wheel.lines.y != 0.0 { wheel.lines.y } else { wheel.scroll.y / self.ctx.options(|options| options.input_options.line_scroll_speed).max(1.0) };
        zoom(&mut self.app.session.view3d, -notches * WHEEL_ZOOM);
        self.wheeled = true;
        true
    }
}

/// Move the camera nearer (negative) or farther by a share of its distance
fn zoom(view: &mut View3d, amount: f32) {
    view.distance = (view.distance * amount.exp()).clamp(*View3d::DISTANCE.start(), *View3d::DISTANCE.end());
}

/// Slide the point the camera orbits so the mesh follows the pointer
fn pan(app: &mut MaterialCraftApp, delta: Vec2, area: Rect) {
    let Some((_, scene)) = &app.view3d.scene else { return };

    let preferences = app.session.camera;
    let speed = preferences.pan_speed / area.height().max(1.0);
    let target = materialcraft_render::pan(scene, &Settings::for_view(&app.session.view3d), delta.x * speed, delta.y * speed);
    app.session.view3d.target = preferences.clamp_target(target);
}

/// Turn the first point light around the scene, switching it on so the drag shows
fn turn_light(app: &mut MaterialCraftApp, delta: Vec2) {
    let light = &mut app.session.view3d.lights[0];
    *light = PointLight { enabled: true, yaw: light.yaw + delta.x * ORBIT_SPEED, pitch: light.pitch - delta.y * ORBIT_SPEED, ..*light }.sanitized();
}

/// Move the first point light nearer to the scene or farther from it
fn move_light(app: &mut MaterialCraftApp, delta: Vec2) {
    let light = &mut app.session.view3d.lights[0];
    *light = PointLight { enabled: true, distance: light.distance + delta.y * LIGHT_DISTANCE_SPEED, ..*light }.sanitized();
}

/// The ray from the camera through the pointer meets the mesh
fn hits_mesh(app: &mut MaterialCraftApp, pointer: Pos2, area: Rect) -> bool {
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return false;
    }

    let scene = super::frame::shown_scene(app);
    let sight = Sight::of(&scene, super::frame::shown_view(app), area.width() / area.height());
    let ray = sight.ray([(pointer.x - area.left()) / area.width(), (pointer.y - area.top()) / area.height()]);
    scene.bvh.closest(ray.origin, ray.dir, f32::MAX).is_some()
}

/// Runs the 3D view's command `id` (`view3d.frame`, `view3d.resetCamera`, `view3d.saveRender`, ...); true when the
/// id was its own.
pub(crate) fn fired(app: &mut MaterialCraftApp, ctx: &egui::Context, id: &str) -> bool {
    match id {
        "view3d.frame" => super::frame_view(app),
        "view3d.resetCamera" => {
            app.run("view.3d.resetCamera", json!({}));
        }
        "view3d.resetSelected" => reset_selected(app),
        "view3d.saveRender" => super::output::save_render(app),
        "view3d.copyRender" => super::output::copy_render(app, ctx),
        "view3d.tool.camera" => app.view3d.tool = Tool::Camera,
        "view3d.tool.light" => app.view3d.tool = Tool::Light,
        "view3d.deselect" => app.view3d.selected = false,
        _ => return false,
    }
    true
}

/// Put back what the active tool moves: where the first light is with the Light tool, else the
/// camera with its lens and the rest of its properties
pub(super) fn reset_selected(app: &mut MaterialCraftApp) {
    if app.view3d.tool == Tool::Light {
        let home = PointLight::first();
        app.run("view.3d", json!({"light1": {"yaw": home.yaw, "pitch": home.pitch, "distance": home.distance}}));
    } else {
        app.run("view.3d.resetCamera", json!({"properties": true}));
    }
}
<<<<<<< HEAD
=======

/// The keys of the view, while the pointer is over it and nothing else has the keyboard
fn keys(app: &mut MaterialCraftApp, ui: &Ui, response: &Response) {
    if !response.hovered() || crate::framework::widget_has_keyboard(ui.ctx()) || crate::shell::modality::Modality::capture(app, ui.ctx()).is_blocked() {
        return;
    }

    let pressed = |modifiers: Modifiers, key: Key| ui.input(|input| input.modifiers.matches_exact(modifiers) && input.key_pressed(key));
    if pressed(Modifiers::NONE, Key::F) {
        super::frame_view(app);
    }
    if pressed(Modifiers::NONE, Key::R) {
        app.run("view.3d.resetCamera", json!({}));
    }
    if pressed(Modifiers::SHIFT, Key::R) {
        reset_selected(app);
    }
    if pressed(Modifiers::ALT, Key::S) {
        super::output::save_render(app);
    }
    if pressed(Modifiers::ALT, Key::C) {
        super::output::copy_render(app, ui.ctx());
    }
    if pressed(Modifiers::NONE, Key::C) {
        app.view3d.tool = Tool::Camera;
    }
    if pressed(Modifiers::NONE, Key::L) {
        app.view3d.tool = Tool::Light;
    }
    if ui.input(|input| input.modifiers.is_none()) && crate::framework::escape_pressed(ui.ctx()) {
        app.view3d.selected = false;
    }
}
>>>>>>> e78378a6e8
