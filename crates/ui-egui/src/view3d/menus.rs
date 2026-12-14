//! The 3D view's menu bar: Scene, Materials, Lights, Camera, Environment, Display and Renderer

use std::cell::RefCell;

use craft_ui::contract::{Props as _, Show as _};
use craft_ui::display::Divider;
use craft_ui::menu::{Menu, MenuBar, MenuItem, MenuTitle};
use egui::Ui;
use materialcraft_engine::Viewpoint;
use materialcraft_engine::geom::view::{HeightTechnique, MeshInfo, Shader};
use materialcraft_engine::view_cmds::SCENES;
use serde_json::json;

use super::Subject;
use crate::MaterialCraftApp;
use crate::i18n::tr;

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    // The bar holds every title's body at once; the bar runs one body per pass and a body never runs inside another,
    // so the borrows never overlap.
    let app = RefCell::new(app);
    let titles = vec![
        MenuTitle::new(tr("Scene"), |ui| scene(&mut app.borrow_mut(), ui)),
        MenuTitle::new(tr("Materials"), |ui| materials(&mut app.borrow_mut(), ui)),
        MenuTitle::new(tr("Lights"), |ui| {
            let app = &mut app.borrow_mut();
            edit_properties(app, ui, Subject::Lights);
            command(app, ui, "Reset Lights", "view.3d.resetLights");
        }),
        MenuTitle::new(tr("Camera"), |ui| camera(&mut app.borrow_mut(), ui)),
        MenuTitle::new(tr("Environment"), |ui| {
            let app = &mut app.borrow_mut();
            edit_properties(app, ui, Subject::Environment);
            command(app, ui, "Reset Environment", "view.3d.resetEnvironment");
        }),
        MenuTitle::new(tr("Display"), |ui| display(&mut app.borrow_mut(), ui)),
        MenuTitle::new(tr("Renderer"), |ui| {
            if MenuItem::new(tr("Edit settings")).show(ui).ran {
                super::inspect(&mut app.borrow_mut(), Subject::Renderer);
            }
            Divider::horizontal().show(ui);
            // The view picks the renderer itself: the GPU one where the device can run it
            let shown = super::renderer_label(&app.borrow());
            for (_, label) in super::RENDERERS {
                MenuItem::new(tr(label)).radio_mark(shown == Some(label)).enabled(false).show(ui);
            }
        }),
    ];
    MenuBar::new(tr("3D view menu"), titles).in_view(true).keyboard(false).show(ui);
}

/// A menu item that runs a command without parameters
fn command(app: &mut MaterialCraftApp, ui: &mut Ui, label: &'static str, id: &str) {
    if MenuItem::new(tr(label)).show(ui).ran {
        app.run(id, json!({}));
    }
}

/// The item that shows a part of the view in the Properties panel
fn edit_properties(app: &mut MaterialCraftApp, ui: &mut Ui, subject: Subject) {
    if MenuItem::new(tr("Edit properties")).show(ui).ran {
        super::inspect(app, subject);
    }
}

/// A check row that switches one boolean `view.3d` setting and leaves the menu open
fn toggle(app: &mut MaterialCraftApp, ui: &mut Ui, label: &'static str, parameter: &str, on: bool) {
    if MenuItem::new(tr(label)).check(on).keep_open(true).show(ui).ran {
        app.run("view.3d", json!({parameter: !on}));
    }
}

/// The built-in meshes in the Scene menu, group by group; the meshes of our own come last
const SCENE_GROUPS: [&[&str]; 3] = [
    &["cube", "cylinder", "plane", "plane_hi_res", "sphere"],
    &["cloth", "material_ball", "rounded_cube", "rounded_cylinder", "sphere_2_tiles", "torus"],
    &["hollow_box", "inner_box"],
];

/// A menu row for a feature the view does not have yet: shown switched off, with a tooltip that says so
fn unavailable(ui: &mut Ui, label: &'static str) {
    MenuItem::new(tr(label)).enabled(false).tooltip(tr("Not available yet")).show(ui);
}

fn scene(app: &mut MaterialCraftApp, ui: &mut Ui) {
    for (index, group) in SCENE_GROUPS.iter().enumerate() {
        if index > 0 {
            Divider::horizontal().show(ui);
        }
        for (id, label) in group.iter().filter_map(|id| SCENES.iter().find(|(scene, _)| scene == id)) {
            if MenuItem::new(tr(label)).radio_mark(app.session.view3d.scene == *id).show(ui).ran {
                app.run("view.3d", json!({"scene": id}));
            }
        }
    }
    let custom = app.session.custom_mesh.as_ref().map(|(name, _)| name.clone());
    if let Some(name) = custom
        && MenuItem::new(name).radio_mark(app.session.view3d.scene == "custom").show(ui).ran
    {
        app.run("view.3d", json!({"scene": "custom"}));
    }
    if MenuItem::new(tr("Load mesh...")).show(ui).ran {
        crate::web_files::load_mesh(app);
    }

    Divider::horizontal().show(ui);
    let uv = app.session.view2d.uv;
    if MenuItem::new(tr("Display UVs in 2D View")).check(uv).show(ui).ran {
        app.run("view.2d", json!({"uv": !uv}));
    }
    Divider::horizontal().show(ui);
    // The mesh as the view shows it, displacement included, kept in the package as an OBJ resource
    if MenuItem::new(tr("Create 3D Resource From Current Scene...")).show(ui).ran {
        super::output::create_resource(app);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        Divider::horizontal().show(ui);
        for (label, with_mesh) in [("Load State File...", false), ("Load State File With Mesh...", true)] {
            if MenuItem::new(tr(label)).show(ui).ran {
                super::output::load_state(app, with_mesh);
            }
        }
    }
    Divider::horizontal().show(ui);
    #[cfg(not(target_arch = "wasm32"))]
    if MenuItem::new(tr("Save Current State...")).show(ui).ran {
        super::output::save_state(app);
    }
    if MenuItem::new(tr("Save Current State As Default")).show(ui).ran {
        super::save_default(app);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        Divider::horizontal().show(ui);
        // The scene's mesh as the view shows it, raised by the height output, as an OBJ file
        if MenuItem::new(tr("Export scene...")).show(ui).ran {
            super::output::export_geometry(app);
        }
        // The same, with one OBJ group per mesh part and its material in an MTL library beside it
        if MenuItem::new(tr("Export scene with layers...")).show(ui).ran {
            super::output::export_layers(app);
        }
    }

    Divider::horizontal().show(ui);
    command(app, ui, "Reset Scene", "view.3d.reset");
}

fn materials(app: &mut MaterialCraftApp, ui: &mut Ui) {
    // The one material shows that it no longer has its default values
    let view = &app.session.view3d;
    let label = if view.material.is_empty() && view.disabled.is_empty() { tr("Default").to_string() } else { tr("Default (overridden)").to_string() };
    Menu::submenu_row(ui, label, |ui, _| {
        edit_properties(app, ui, Subject::Material);
        Divider::horizontal().show(ui);
        for &shader in Shader::ALL {
            shader_item(app, ui, shader);
        }

        Divider::horizontal().show(ui);
        if MenuItem::new(tr("Reset Common Parameters")).show(ui).ran {
            app.run("view.3d.resetMaterial", json!({"common": true}));
        }
        if MenuItem::new(tr("Reset Material")).show(ui).ran {
            app.run("view.3d.resetMaterial", json!({}));
            app.run("view.3d.clear", json!({}));
        }
        command(app, ui, "Clear material assignments", "view.3d.clear");
    });
    // A mesh has one material for now
    unavailable(ui, "Add");
}

/// A shader in the Materials menu: one with height opens its techniques, the mesh information
/// shader opens what it can show
fn shader_item(app: &mut MaterialCraftApp, ui: &mut Ui, shader: Shader) {
    let view = &app.session.view3d;
    let (current, technique, mesh_info) = (view.shader == shader, view.technique, view.mesh_info);
    let label = if shader == Shader::default() { format!("{} [{}]", tr(shader.label()), tr("Default")) } else { tr(shader.label()).to_string() };

    if shader == Shader::MeshInfo {
        Menu::submenu_row(ui, label, |ui, _| {
            for &shown in MeshInfo::ALL {
                if MenuItem::new(tr(shown.label())).radio_mark(current && mesh_info == shown).show(ui).ran {
                    app.run("view.3d", json!({"shader": shader.id(), "meshInfo": shown.id()}));
                }
            }
        });
    } else if shader.shows_height() {
        Menu::submenu_row(ui, label, |ui, _| {
            for &choice in HeightTechnique::ALL {
                if MenuItem::new(tr(choice.label())).radio_mark(current && technique == choice).show(ui).ran {
                    app.run("view.3d", json!({"shader": shader.id(), "technique": choice.id()}));
                }
            }
        });
    } else if MenuItem::new(label).radio_mark(current).show(ui).ran {
        app.run("view.3d", json!({"shader": shader.id()}));
    }
}

fn camera(app: &mut MaterialCraftApp, ui: &mut Ui) {
    edit_properties(app, ui, Subject::Camera);
    Divider::horizontal().show(ui);
    // The chord rows are catalog commands: their labels and chords come from the command board and a pick fires
    // through the runtime to `view3d::fired`.
    MenuItem::command("view3d.frame").show(ui);
    MenuItem::heading(tr("Viewpoint")).show(ui);
    for viewpoint in Viewpoint::ALL {
        if MenuItem::new(tr(viewpoint.label)).show(ui).ran {
            app.run("view.3d.viewpoint", json!({"name": viewpoint.id}));
        }
    }

    Divider::horizontal().show(ui);
    MenuItem::command("view3d.saveRender").show(ui);
    MenuItem::command("view3d.copyRender").show(ui);

    Divider::horizontal().show(ui);
    MenuItem::command("view3d.resetCamera").show(ui);
    MenuItem::command("view3d.resetSelected").show(ui);
}

fn display(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let view = app.session.view3d.clone();
    toggle(app, ui, "Axis", "axis", view.show_axis);
    toggle(app, ui, "Grid", "grid", view.show_grid);

    Divider::horizontal().show(ui);
    toggle(app, ui, "Render time", "renderTime", view.render_time);
    toggle(app, ui, "Samples", "showSamples", view.show_samples);

    Divider::horizontal().show(ui);
    toggle(app, ui, "Resolution", "resolution", view.show_resolution);
    toggle(app, ui, "Scene stats", "sceneStats", view.scene_stats);
    toggle(app, ui, "FPS", "fps", view.fps);

    // Helpers of our own
    Divider::horizontal().show(ui);
    toggle(app, ui, "Wireframe", "wireframe", view.wireframe);
    toggle(app, ui, "Backface culling", "backfaceCulling", view.backface_culling);
    toggle(app, ui, "Bounding box", "boundingBox", view.bounding_box);
    toggle(app, ui, "Light", "lightHelpers", view.light_helpers);
    toggle(app, ui, "Vertex tangent space", "vertexTangentSpace", view.vertex_tangent_space);
}
