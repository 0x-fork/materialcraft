//! The JSON control channel: agents drive the running app with the same commands as the menus,
//! inspect session and UI state, invoke menu items, synthesize mouse and keyboard input and take
//! screenshots.
//!
//! Methods (params as JSON objects):
//! - `command.run {id, params?}`: run an engine command (programmatic: never opens a dialog).
//! - `command.list {filter?}`: every command with params docs and enabled state.
//! - `session.inspect`: package, graph, nodes, wires, parameters, cook results, views, history.
//! - `ui.inspect`: the UI state (panels, windows, graph camera, node rectangles and ports on screen).
//! - `ui.menu.list` / `ui.menu.invoke {id}`: the menu catalog; behave like a menu click, so behind
//!   a dialog or prompt an item lists as disabled and invoking it returns an error, except the
//!   commands [`crate::shell::modality::Modality::allows`] lets through.
//! - `ui.set {...}`: merge fields into the UI state (e.g. `{"prefs": {"thumbnails": false}}`).
//! - `ui.input {events}`: synthetic pointer, wheel, key and text input (see [`parse_events`]).
//! - `view.screenshot {view?: "3d"|"2d"}`: PNG of a view, base64.
//! - `ui.screenshot`: PNG of the whole window (replies after the next frame).
//! - `ui.resize {width, height}`: the window's inner size in points.
//!
//! Requests from agents (the ArtCraft Launcher's switch, [`crate::agents`]) also have
//! `agent.folders` and the file tools' methods (`package.open`, `package.save`, `bitmap.import`,
//! `outputs.export`, `material.export`), which open and save files only below the agent folders;
//! host paths, menu items that write the package's own file and UI state that names files are
//! refused for them, also for the clicks and shortcuts their `ui.input` makes ([`handle_agent`]).

use std::sync::mpsc::{Receiver, Sender, channel};

use base64::Engine as _;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use serde_json::{Value, json};

use crate::MaterialCraftApp;

pub struct ControlRequest {
    pub method: String,
    pub params: Value,
    pub reply: Sender<Value>,
    /// An agent's request (the open window's agent link) and the folders it is held to; `None` for
    /// the person's own `--control` channel.
    #[cfg(not(target_arch = "wasm32"))]
    pub agent: Option<std::sync::Arc<crate::agents::AgentScope>>,
}

impl ControlRequest {
    pub fn new(method: String, params: Value) -> (ControlRequest, Receiver<Value>) {
        let (tx, rx) = channel();
        (
            ControlRequest {
                method,
                params,
                reply: tx,
                #[cfg(not(target_arch = "wasm32"))]
                agent: None,
            },
            rx,
        )
    }

    /// An agent's request, held to the folders of `scope`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn for_agent(method: String, params: Value, reply: Sender<Value>, scope: std::sync::Arc<crate::agents::AgentScope>) -> ControlRequest {
        ControlRequest { method, params, reply, agent: Some(scope) }
    }
}

/// One frame's worth of synthetic input (modifiers ride on each event).
#[derive(Clone, Debug, Default)]
pub struct Scripted {
    pub events: Vec<Event>,
}

fn ok(v: Value) -> Value {
    json!({ "ok": true, "result": v })
}

fn err(e: impl std::fmt::Display) -> Value {
    json!({ "ok": false, "error": e.to_string() })
}

pub fn poll(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    // The `--control` channel and the agent link's server (the ArtCraft Launcher's switch) feed the same method table
    let own: Vec<ControlRequest> = app.control.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
    let reqs: Vec<ControlRequest> = own.into_iter().chain(agent_requests(app, ctx)).collect();
    for r in reqs {
        #[cfg(not(target_arch = "wasm32"))]
        let fit = r.agent.is_some();
        #[cfg(target_arch = "wasm32")]
        let fit = false;
        if r.method == "ui.screenshot" {
            // Captured from the UI pass (`request_screenshots`), where viewport commands land
            app.pending_screenshots.push((r.reply, fit));
            ctx.request_repaint();
            continue;
        }

        #[cfg(not(target_arch = "wasm32"))]
        let reply = match &r.agent {
            Some(scope) => handle_agent(app, ctx, &r.method, &r.params, scope),
            None => handle(app, ctx, &r.method, &r.params),
        };
        #[cfg(target_arch = "wasm32")]
        let reply = handle(app, ctx, &r.method, &r.params);
        let _ = r.reply.send(reply);
        ctx.request_repaint();
    }
}

/// This frame's requests from the agent link (the ArtCraft Launcher's switch).
#[cfg(not(target_arch = "wasm32"))]
fn agent_requests(app: &mut MaterialCraftApp, ctx: &egui::Context) -> Vec<ControlRequest> {
    app.agents.as_mut().map(|agents| agents.sync(ctx)).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
fn agent_requests(_: &mut MaterialCraftApp, _: &egui::Context) -> Vec<ControlRequest> {
    Vec::new()
}

/// Agents in the open window: where the link stands (`port`, `launchFlags`, `problem`), the suite's
/// `AI-MCP` flag and whether agents may use the window now (the launcher's switch, or Let AI agents use this window
/// without the flag); `null` without a link.
#[cfg(not(target_arch = "wasm32"))]
fn agents_state(app: &MaterialCraftApp) -> Value {
    app.agents.as_ref().map_or(Value::Null, crate::agents::Agents::inspect)
}

#[cfg(target_arch = "wasm32")]
fn agents_state(_: &MaterialCraftApp) -> Value {
    Value::Null
}

/// A screenshot reply: `{width, height, png}` with the PNG in base64. `fit` downscales it to the
/// size an agent's reply may have (the agent link's server sends at most 8 MiB per reply).
fn png_reply(w: u32, h: u32, png: Vec<u8>, fit: bool) -> Result<Value, String> {
    #[cfg(not(target_arch = "wasm32"))]
    let (w, h, png) = if fit {
        use materialcraft_automation::budgets::{MAX_PNG_SIDE, fit_png};
        let png = fit_png(png, MAX_PNG_SIDE).map_err(|e| e.to_string())?;
        // The size from the refit PNG's header (IHDR: width and height, big-endian, at bytes 16 and 20)
        let at = |i: usize| png.get(i..i + 4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes);
        (at(16).unwrap_or(w), at(20).unwrap_or(h), png)
    } else {
        (w, h, png)
    };
    #[cfg(target_arch = "wasm32")]
    let _ = fit;
    Ok(json!({ "width": w, "height": h, "png": base64::engine::general_purpose::STANDARD.encode(png) }))
}

/// The file tools' methods: an agent opens and saves files only below its agent folders.
#[cfg(not(target_arch = "wasm32"))]
const AGENT_FILE_METHODS: [&str; 5] = ["package.open", "package.save", "bitmap.import", "outputs.export", "material.export"];

/// Menu items that write a package's own file, or hand it to another program, without asking where.
#[cfg(not(target_arch = "wasm32"))]
const WRITES_OWN_FILE: [&str; 3] = ["file.save", "file.saveAll", "file.sendToTextureCraft"];

/// UI state that names files and folders on this computer (the recent list, the Export window's
/// destinations): an agent's `ui.set` may not change it.
#[cfg(not(target_arch = "wasm32"))]
const NAMES_FILES: [&str; 3] = ["recent", "export", "exportDraft"];

/// An agent's request: the agent folders' file tools, and the methods every caller has with what
/// could reach files outside the agent folders refused. What it starts runs as agent-driven
/// ([`MaterialCraftApp::agent_driven`]), and so do the frames of input it queues. The person's own
/// `--control` channel is [`handle`].
#[cfg(not(target_arch = "wasm32"))]
pub fn handle_agent(app: &mut MaterialCraftApp, ctx: &egui::Context, method: &str, params: &Value, scope: &crate::agents::AgentScope) -> Value {
    let id = params.get("id").and_then(Value::as_str).unwrap_or_default();
    let refused = match method {
        materialcraft_automation::agents::FOLDERS_METHOD => return ok(materialcraft_automation::agents::folders_answer(&scope.folders)),
        m if AGENT_FILE_METHODS.contains(&m) => return agent_files(app, m, params, scope).map_or_else(err, ok),
        "command.run" => materialcraft_automation::workspace::authorize_command(id, params.get("params").unwrap_or(&Value::Null)).err().map(|e| e.to_string()),
        "ui.menu.invoke" if WRITES_OWN_FILE.contains(&id) => Some(format!(
            "`{id}` writes a package's own file, which may be outside the agent folders: use package_save with a path relative to the write folder (agent_folders)"
        )),
        "ui.set" => NAMES_FILES.iter().find(|key| params.get(**key).is_some()).map(|key| {
            format!("agents can't set `{key}`: it names files and folders on this computer; use the file tools with paths relative to the agent folders (agent_folders)")
        }),
        "view.screenshot" => {
            let shown = if params.get("view").and_then(Value::as_str) == Some("2d") { &app.view2d.shown } else { &app.view3d.shown };
            return match shown.as_ref().and_then(|(w, h, px)| encode_png(*w, *h, px.as_ref().clone())) {
                Some((w, h, png)) => png_reply(w, h, png, true).map_or_else(err, ok),
                None => err("that view has not drawn anything yet"),
            };
        }
        _ => None,
    };
    if let Some(why) = refused {
        return err(why);
    }
    let queued = app.input_queue.len();
    app.agent_request = true;
    let reply = handle(app, ctx, method, params);
    app.agent_request = false;
    // The clicks and shortcuts of the input it queued run in the next frames, still as the agent's
    if app.input_queue.len() > queued {
        app.agent_input = true;
    }
    reply
}

/// A file tool's method on the window's package, with file access only below the agent folders: the
/// headless session's own code ([`materialcraft_automation::Headless`]) runs on the window's session
/// for this one request.
#[cfg(not(target_arch = "wasm32"))]
fn agent_files(app: &mut MaterialCraftApp, method: &str, params: &Value, scope: &crate::agents::AgentScope) -> Result<Value, String> {
    let mut params = params.clone();
    let rel = |folder: Option<&std::path::Path>, path: &str| relative_in(folder, std::path::Path::new(path));
    match method {
        // The package's own file, when it is in the write folder
        "package.save" if params.get("path").is_none_or(Value::is_null) => {
            let own = app.session.path.clone().ok_or("the package has no file yet: give `path`, relative to the write folder (agent_folders)")?;
            let inside = rel(scope.write_folder(), &own)
                .ok_or("the package's own file is outside the folder agents can save to: give `path`, relative to the write folder (agent_folders)")?;
            params["path"] = json!(inside);
        }
        // As File > Save As does: a file another open package uses is not written over
        "package.save" => {
            if let (Some(folder), Some(path)) = (scope.write_folder(), params.get("path").and_then(Value::as_str))
                && let Ok(relative) = materialcraft_automation::workspace::relative_path(&materialcraft_engine::file_cmds::package_path(path))
                && another_package_uses(app, &folder.join(relative))
            {
                return Err("another open package already uses this file: save to another name".into());
            }
        }
        // A package the window already has open from the read folder is brought forward, not opened twice
        "package.open" => {
            // Only a path the workspace accepts (relative, inside the read folder) may name an open package; any other goes
            // to the confined open below, which refuses it
            if let (Some(folder), Some(path)) = (scope.read_folder(), params.get("path").and_then(Value::as_str))
                && let Ok(relative) = materialcraft_automation::workspace::relative_path(path)
            {
                let full = folder.join(relative).display().to_string();
                if let Some((document, ..)) = app.session.open_packages().into_iter().find(|entry| entry.2 == Some(full.as_str())) {
                    app.session.activate_document(document).map_err(|e| e.to_string())?;
                    return Ok(materialcraft_engine::inspect::session(&app.session, None));
                }
            }
        }
        _ => {}
    }
    crate::properties::GraphPropertyDraft::commit(app);
    let spare = match app.agent_spare.take() {
        Some(spare) => spare,
        None => materialcraft_engine::Session::new(Default::default()),
    };
    let session = std::mem::replace(&mut app.session, spare);
    let mut headless = materialcraft_automation::Headless::confined(session, scope.workspace.clone());
    let result = headless.handle(method, &params);
    app.agent_spare = Some(std::mem::replace(&mut app.session, headless.into_session()));
    // Workspace paths are relative; the window keeps the file's real path, so Save and the title
    // name the file the agent opened or saved
    let folder = if method == "package.save" { scope.write_folder() } else { scope.read_folder() };
    if let (Some(folder), Some(path)) = (folder, app.session.path.clone().filter(|p| std::path::Path::new(p).is_relative())) {
        app.session.path = Some(folder.join(path).display().to_string());
    }
    let result = result.map_err(|e| e.to_string())?;
    match method {
        "package.open" => {
            app.ui.frame_all = true;
            app.toast(format!("{} {}", crate::i18n::tr("An AI agent opened"), app.session.path.clone().unwrap_or_default()), false);
            crate::windows::after_open(app);
        }
        "package.save" => app.toast(format!("{} {}", crate::i18n::tr("An AI agent saved"), app.session.path.clone().unwrap_or_default()), false),
        _ => {}
    }
    // The views and thumbnails follow what the agent opened or imported
    if matches!(method, "package.open" | "bitmap.import") {
        app.session.dirty = true;
    }
    Ok(result)
}

/// Whether an open package other than the active one has its file at `destination`.
#[cfg(not(target_arch = "wasm32"))]
fn another_package_uses(app: &MaterialCraftApp, destination: &std::path::Path) -> bool {
    let same = |path: &str| {
        let path = std::path::Path::new(path);
        path == destination || std::fs::canonicalize(path).is_ok_and(|a| std::fs::canonicalize(destination).is_ok_and(|b| a == b))
    };
    app.session.open_packages().into_iter().any(|entry| entry.0 != app.session.document_id && entry.2.is_some_and(same))
}

/// `path` relative to `folder` with forward slashes, when it lies below it.
#[cfg(not(target_arch = "wasm32"))]
fn relative_in(folder: Option<&std::path::Path>, path: &std::path::Path) -> Option<String> {
    let rel = path.strip_prefix(folder?).ok()?;
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Ask for one window capture answering every pending `ui.screenshot` (call from the UI pass).
pub fn request_screenshots(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    if app.pending_screenshots.is_empty() {
        return;
    }

    let replies = std::mem::take(&mut app.pending_screenshots);
    let repaint = ctx.clone();
    let callback = egui::ScreenshotCallback::new(move |img| {
        let encoded = encode_png(img.size[0] as u32, img.size[1] as u32, img.pixels.iter().flat_map(|c| c.to_array()).collect());
        for (r, fit) in &replies {
            let answer = encoded
                .clone()
                .ok_or_else(|| "could not encode the screenshot".to_string())
                .and_then(|(w, h, png)| png_reply(w, h, png, *fit))
                .map_or_else(err, ok);
            let _ = r.send(answer);
        }

        repaint.request_repaint();
    });
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(callback));
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
    ctx.request_repaint();
}

pub(crate) fn encode_png(w: u32, h: u32, rgba: Vec<u8>) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some((w, h, png))
}

/// Feed the next frame of scripted input to egui (from `eframe::App::raw_input_hook`).
pub fn feed_input(app: &mut MaterialCraftApp, raw: &mut egui::RawInput) {
    // Input an agent queued stays its own through the frame that ran its last step: shortcuts and
    // clicks act in the frame their events arrive
    if app.input_queue.is_empty() {
        app.agent_input = false;
    }
    if let Some(step) = app.input_queue.pop_front() {
        raw.events.extend(step.events);
    }
}

fn point(v: &Value, key: &str) -> Option<Pos2> {
    let a = v.get(key)?.as_array()?;
    let (x, y) = (a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32);
    (x.is_finite() && y.is_finite()).then(|| pos2(x, y))
}

fn button(v: &Value) -> PointerButton {
    match v.get("button").and_then(Value::as_str) {
        Some("right" | "secondary") => PointerButton::Secondary,
        Some("middle") => PointerButton::Middle,
        _ => PointerButton::Primary,
    }
}

fn modifiers(v: &Value) -> Modifiers {
    let mut m = Modifiers::NONE;
    for k in v.get("modifiers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        match k.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => {
                // A shortcut's Ctrl is Command on macOS, where the real Control key is a different chord
                m.ctrl = !cfg!(target_os = "macos");
                m.command = true;
            }
            "shift" => m.shift = true,
            "alt" | "option" => m.alt = true,
            "cmd" | "command" | "meta" => {
                m.mac_cmd = cfg!(target_os = "macos");
                m.command = true;
            }
            _ => {}
        }
    }
    m
}

/// Frames of input for a list of event descriptions. Each press, release and move lands on its
/// own frame, so egui sees real clicks and drags.
pub fn parse_events(list: &[Value]) -> Result<Vec<Scripted>, String> {
    const MAX_INPUT_FRAMES: usize = 10_000;
    let mut frames = Vec::new();
    let frame = |events: Vec<Event>, _modifiers: Modifiers| Scripted { events };
    for (i, e) in list.iter().enumerate() {
        let ty = e.get("type").and_then(Value::as_str).ok_or(format!("event {i}: `type` is required"))?;
        let mods = modifiers(e);
        let need = |k: &str| point(e, k).ok_or(format!("event {i} ({ty}): `{k}` [x, y] is required"));
        match ty {
            "move" => frames.push(frame(vec![Event::PointerMoved(need("pos")?)], mods)),
            "down" | "up" => {
                let pos = need("pos")?;
                frames
                    .push(frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: button(e), pressed: ty == "down", modifiers: mods }], mods));
            }
            "click" | "doubleClick" => {
                let pos = need("pos")?;
                let b = button(e);
                let times = if ty == "click" { 1 } else { 2 };
                frames.push(frame(vec![Event::PointerMoved(pos)], mods));
                for _ in 0..times {
                    frames.push(frame(vec![Event::PointerButton { pos, button: b, pressed: true, modifiers: mods }], mods));
                    frames.push(frame(vec![Event::PointerButton { pos, button: b, pressed: false, modifiers: mods }], mods));
                }
            }
            "drag" => {
                let (from, to) = (need("from")?, need("to")?);
                let b = button(e);
                let steps = e.get("steps").and_then(Value::as_u64).unwrap_or(8).clamp(1, 120) as usize;
                frames.push(frame(vec![Event::PointerMoved(from)], mods));
                frames.push(frame(vec![Event::PointerButton { pos: from, button: b, pressed: true, modifiers: mods }], mods));
                for s in 1..=steps {
                    let t = s as f32 / steps as f32;
                    frames.push(frame(vec![Event::PointerMoved(from + (to - from) * t)], mods));
                }
                frames.push(frame(vec![Event::PointerButton { pos: to, button: b, pressed: false, modifiers: mods }], mods));
            }
            "scroll" => {
                let pos = need("pos")?;
                let d = point(e, "delta").unwrap_or(pos2(0.0, -120.0));
                frames.push(frame(
                    vec![
                        Event::PointerMoved(pos),
                        Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: vec2(d.x, d.y),
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Unknown,
                            modifiers: mods,
                        },
                    ],
                    mods,
                ));
            }
            "key" => {
                let name = e.get("key").and_then(Value::as_str).ok_or(format!("event {i} (key): `key` is required"))?;
                let key = Key::from_name(name).ok_or(format!("event {i}: unknown key `{name}`"))?;
                frames.push(frame(vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: mods }], mods));
                frames.push(frame(vec![Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers: mods }], mods));
            }
            "text" => {
                let t = e.get("text").and_then(Value::as_str).ok_or(format!("event {i} (text): `text` is required"))?;
                frames.push(frame(vec![Event::Text(t.to_string())], mods));
            }
            other => return Err(format!("event {i}: unknown type `{other}`")),
        }

        if frames.len() > MAX_INPUT_FRAMES {
            return Err("too many input events".into());
        }
    }

    Ok(frames)
}

/// Recursive JSON merge: objects merge key by key, anything else in `patch` replaces `dst`.
fn merge_json(dst: &mut Value, patch: &Value) {
    match (dst, patch) {
        (Value::Object(d), Value::Object(p)) => {
            for (k, v) in p {
                match d.get_mut(k) {
                    Some(slot) => merge_json(slot, v),
                    None => {
                        d.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

pub fn handle(app: &mut MaterialCraftApp, ctx: &egui::Context, method: &str, p: &Value) -> Value {
    match crate::cook::guard("control request", || Ok(handle_inner(app, ctx, method, p))) {
        Ok(v) => v,
        Err(e) => {
            app.session.dirty = false;
            err(e)
        }
    }
}

fn handle_inner(app: &mut MaterialCraftApp, ctx: &egui::Context, method: &str, p: &Value) -> Value {
    match method {
        "ping" => ok(json!("pong")),
        "ui.resize" => {
            let size = |k: &str| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).map(|v| v.clamp(640.0, 7680.0) as f32);
            match (size("width"), size("height")) {
                (Some(w), Some(h)) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(w, h)));
                    ok(Value::Null)
                }
                _ => err("`width` and `height` (points, 640..7680) are required"),
            }
        }
        "command.run" => {
            let Some(id) = p.get("id").and_then(Value::as_str) else { return err("`id` is required") };
            let params = p.get("params").cloned().unwrap_or(Value::Null);
            if matches!(id, "view.3d.saveRender" | "view.3d.exportGeometry" | "view.2d.copyImage") {
                return displayed_command(app, ctx, id, &params);
            }

            match crate::cook::guard("command request", || {
                Ok(materialcraft_engine::commands::execute_request(&mut app.session, id, &params).map_err(|error| error.to_string()))
            }) {
                Ok(Ok(v)) => {
                    app.sync_preferences_after_command(id);
                    app.close_subgraph_after(id);
                    ok(v)
                }
                Ok(Err(e)) => err(e),
                Err(e) => {
                    app.session.dirty = false;
                    err(e)
                }
            }
        }
        "command.list" => ok(materialcraft_engine::commands::list(&app.session, p.get("filter").and_then(Value::as_str))),
        "session.inspect" => {
            match crate::cook::guard("session.inspect", || {
                app.session.cook_if_dirty();
                if app.session.graph().is_err() {
                    return Err(format!("invalid graph {}", app.session.graph));
                }

                Ok(materialcraft_engine::inspect::session(&app.session, None))
            }) {
                Ok(v) => ok(v),
                Err(e) => {
                    app.session.dirty = false;
                    err(e)
                }
            }
        }
        "ui.inspect" => {
            let rect = |r: egui::Rect| json!([r.min.x, r.min.y, r.width(), r.height()]);
            let target = crate::graph::editor_target::EditorTarget::resolve(app);
            let (view, nodes, ports) = (app.graph.view, &app.graph.rects, &app.graph.ports);
            ok(json!({
                "state": app.ui,
                "graphView": rect(view),
                "selection": app.session.selection,
                "inspectedNode": app.graph.inspected_node,
                "inspectedGraph": app.inspected_graph.map(|target| json!({"document": target.document, "graph": target.graph})),
                "inspectedFolder": app.inspected_folder.as_ref().map(|(document, path)| json!({"document": document, "folder": path})),
                "subgraph": match target {
                    crate::graph::editor_target::EditorTarget::Function => app.function_editor.as_ref()
                        .map(|editor| json!({"kind": "function", "graph": app.session.graph, "node": editor.node, "target": editor.command_target(), "selection": editor.selection, "selectedWires": editor.selected_wires, "inspectedNode": editor.inspected_node})),
                    crate::graph::editor_target::EditorTarget::Pattern => app.pattern_editor.as_ref()
                        .map(|editor| json!({"kind": "pattern", "graph": editor.graph, "node": editor.node.0, "selection": editor.selection, "selectedWires": editor.selected_wires, "inspectedNode": editor.inspected_node})),
                    crate::graph::editor_target::EditorTarget::Material => None,
                },
                "annotationSelection": app.session.annotation_selection,
                "annotationTarget": app.session.annotation_target,
                "pins": app.graph.pins.iter().map(|(id, bounds)| json!({"id": id, "rect": rect(*bounds)})).collect::<Vec<_>>(),
                "frames": app.graph.frames.iter().map(|(id, bounds)| json!({"id": id, "rect": rect(*bounds)})).collect::<Vec<_>>(),
                "comments": app.graph.comments.iter().map(|(id, bounds)| json!({"id": id, "rect": rect(*bounds)})).collect::<Vec<_>>(),
                "nodes": nodes.iter().map(|(id, r)| json!({"id": id.0, "rect": rect(*r)})).collect::<Vec<_>>(),
                "ports": ports.iter().map(|port| json!({
                    "node": port.node.0,
                    "port": port.port,
                    "label": port.label,
                    "output": port.output,
                    "pos": [port.pos.x, port.pos.y],
                })).collect::<Vec<_>>(),
                "fps": app.fps,
                "uiMs": app.ui_ms,
                "cooking": app.cooker.busy(),
                "render3dMs": app.view3d.render_ms,
                "toasts": app.toasts.iter().map(|t| json!({"text": t.text, "error": t.error})).collect::<Vec<_>>(),
                "agents": agents_state(app),
            }))
        }
        "ui.menu.list" => ok(crate::menus::list(app, ctx)),
        "ui.menu.invoke" => {
            let Some(id) = p.get("id").and_then(Value::as_str) else { return err("`id` is required") };
            if !crate::menus::implemented(id) {
                return err(format!("menu item `{id}` is not implemented"));
            }

            let modality = crate::shell::modality::Modality::capture(app, ctx);
            if let crate::shell::modality::Modality::Blocked(blocker) = modality
                && !modality.allows(id)
            {
                return err(format!("menu item `{id}` cannot run while {} is open", blocker.name()));
            }

            crate::menus::invoke(app, ctx, id);
            ok(Value::Null)
        }
        "ui.set" => {
            let mut cur = serde_json::to_value(&app.ui).unwrap_or(Value::Null);
            if p.is_object() {
                merge_json(&mut cur, p);
            }

            match serde_json::from_value::<crate::state::UiState>(cur) {
                Ok(mut ui) => {
                    ui.graph_camera = ui.graph_camera.sanitized();
                    ui.image_camera = ui.image_camera.sanitized();
                    ui.windows.unsaved = app.ui.windows.unsaved.clone();
                    app.ui = ui;
                    ok(Value::Null)
                }
                Err(e) => err(format!("invalid UI state: {e}")),
            }
        }
        "ui.input" => {
            let Some(list) = p.get("events").and_then(Value::as_array) else { return err("`events` (an array) is required") };
            match parse_events(list) {
                Ok(frames) => {
                    let n = frames.len();
                    app.input_queue.extend(frames);
                    ctx.request_repaint();
                    ok(json!({"frames": n}))
                }
                Err(e) => err(e),
            }
        }
        "view.screenshot" => {
            let shown = if p.get("view").and_then(Value::as_str) == Some("2d") { &app.view2d.shown } else { &app.view3d.shown };
            match shown.as_ref().and_then(|(w, h, px)| encode_png(*w, *h, px.as_ref().clone())) {
                Some((w, h, png)) => ok(json!({ "width": w, "height": h, "png": base64::engine::general_purpose::STANDARD.encode(png) })),
                None => err("that view has not drawn anything yet"),
            }
        }
        other => err(format!("unknown method `{other}`")),
    }
}

/// Give a programmatic command the same currently displayed bytes the toolbar or dialog uses
fn displayed_command(app: &mut MaterialCraftApp, ctx: &egui::Context, id: &str, params: &Value) -> Value {
    use materialcraft_engine::DisplaySnapshot;

    let snapshot = match id {
        "view.3d.saveRender" => app.view3d.shown.as_ref().map(|(width, height, pixels)| DisplaySnapshot::render(*width, *height, pixels.clone())),
        "view.3d.exportGeometry" => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                crate::view3d::displayed_mesh(app).map(DisplaySnapshot::geometry)
            }
            #[cfg(target_arch = "wasm32")]
            {
                return err("exporting geometry by path needs the desktop app");
            }
        }
        "view.2d.copyImage" => {
            app.view2d.shown.as_ref().map(|(width, height, pixels)| DisplaySnapshot::image(*width, *height, pixels.clone(), app.view2d.shown_premultiplied))
        }
        _ => return err(format!("unknown display command `{id}`")),
    };
    let Some(snapshot) = snapshot else { return err("that view has not drawn anything yet") };

    app.session.begin_display_handoff(snapshot);
    let result = crate::cook::guard("command request", || {
        Ok(materialcraft_engine::commands::execute_request(&mut app.session, id, params).map_err(|error| error.to_string()))
    });
    let output = app.session.finish_display_handoff();
    match result {
        Ok(Ok(value)) if id == "view.2d.copyImage" => {
            let Some((width, height, pixels, premultiplied)) = output.and_then(DisplaySnapshot::into_image) else {
                return err("the copy command returned no displayed image");
            };
            let size = [width as usize, height as usize];
            let image =
                if premultiplied { egui::ColorImage::from_rgba_premultiplied(size, &pixels) } else { egui::ColorImage::from_rgba_unmultiplied(size, &pixels) };
            ctx.copy_image(image);
            ok(value)
        }
        Ok(Ok(value)) => ok(value),
        Ok(Err(error)) | Err(error) => err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_events_become_frames() {
        let list = vec![
            json!({"type": "click", "pos": [10, 20]}),
            json!({"type": "drag", "from": [0, 0], "to": [100, 0], "steps": 4}),
            json!({"type": "key", "key": "Space"}),
            json!({"type": "text", "text": "blur"}),
            json!({"type": "scroll", "pos": [5, 5], "delta": [0, -60]}),
        ];
        let f = parse_events(&list).unwrap();

        // click: move, press, release; drag: move, press, 4 moves, release; key: 2; text 1; scroll 1
        assert_eq!(f.len(), 3 + 7 + 2 + 1 + 1);
        assert!(parse_events(&[json!({"type": "key", "key": "NoSuchKey"})]).is_err());
        assert!(parse_events(&[json!({"type": "click"})]).is_err());
        assert!(parse_events(&[json!({"pos": [1, 2]})]).is_err());
    }

    fn app() -> MaterialCraftApp {
        MaterialCraftApp::headless(materialcraft_engine::sample_session(), crate::state::UiState::default())
    }

    #[test]
    fn a_menu_item_returns_an_error_behind_a_dialog() {
        let mut app = app();
        let ctx = egui::Context::default();
        app.ui.windows.unsaved = Some(crate::unsaved::Guarded::Quit);

        let reply = handle(&mut app, &ctx, "ui.menu.invoke", &json!({"id": "ui.export"}));
        assert_eq!(reply["ok"], json!(false), "{reply}");
        assert_eq!(reply["error"], json!("menu item `ui.export` cannot run while the unsaved-changes prompt is open"), "{reply}");
        assert!(!app.ui.windows.export);

        let list = handle(&mut app, &ctx, "ui.menu.list", &json!({}));
        assert!(list["result"].as_array().unwrap().iter().all(|item| item["enabled"] == json!(false)), "{list}");

        app.ui.windows.unsaved = None;
        let reply = handle(&mut app, &ctx, "ui.menu.invoke", &json!({"id": "ui.export"}));
        assert_eq!(reply["ok"], json!(true), "{reply}");
        assert!(app.ui.windows.export);
    }

    #[test]
    fn a_menu_item_reports_the_blocker_behind_a_file_dialog_or_an_update_window() {
        let ctx = egui::Context::default();
        let mut behind_dialog = app();
        behind_dialog.dialogs.ask(craft_dialogs::FileDialog::open(), crate::native_dialogs::Then::OpenPackage);
        assert_eq!(handle(&mut behind_dialog, &ctx, "ui.menu.invoke", &json!({"id": "file.open"}))["ok"], json!(true));
        let reply = handle(&mut behind_dialog, &ctx, "ui.menu.invoke", &json!({"id": "file.save"}));
        assert_eq!(reply["error"], json!("menu item `file.save` cannot run while a file dialog is open"), "{reply}");
        let list = handle(&mut behind_dialog, &ctx, "ui.menu.list", &json!({}));
        let open = list["result"].as_array().unwrap().iter().find(|item| item["id"] == json!("file.open")).unwrap();
        assert_eq!(open["enabled"], json!(true), "{list}");

        let mut behind_update = app();
        crate::updates_ui::open_prompt_for_test(&mut behind_update);
        let reply = handle(&mut behind_update, &ctx, "ui.menu.invoke", &json!({"id": "ui.export"}));
        assert_eq!(reply["error"], json!("menu item `ui.export` cannot run while an update window is open"), "{reply}");
    }

    #[test]
    fn command_run_stays_available_behind_a_dialog() {
        let mut app = app();
        let ctx = egui::Context::default();
        app.ui.windows.unsaved = Some(crate::unsaved::Guarded::Quit);
        let reply = handle(&mut app, &ctx, "command.run", &json!({"id": "edit.selectAll"}));
        assert_eq!(reply["ok"], json!(true), "{reply}");
        assert_eq!(app.ui.windows.unsaved, Some(crate::unsaved::Guarded::Quit));
    }

    #[test]
    fn ui_set_merges_nested_objects_instead_of_resetting_siblings() {
        let mut app = app();
        let ctx = egui::Context::default();
        app.ui.prefs.ui_scale = 1.5;
        app.ui.prefs.autosave_minutes = 9;
        let r = handle(&mut app, &ctx, "ui.set", &json!({"prefs": {"thumbnails": false}}));
        assert_eq!(r["ok"], json!(true), "{r}");
        assert!(!app.ui.prefs.thumbnails);
        assert_eq!(app.ui.prefs.ui_scale, 1.5);
        assert_eq!(app.ui.prefs.autosave_minutes, 9);
    }

    #[test]
    fn cache_commands_and_saved_preferences_stay_in_sync() {
        let mut app = app();
        let ctx = egui::Context::default();
        let reply = handle(&mut app, &ctx, "command.run", &json!({"id": "library.cache.configure", "params": {"diskMib": 256, "maxPreviews": 8000}}));

        assert_eq!(reply["ok"], json!(true), "{reply}");

        app.apply_prefs();

        assert_eq!(app.ui.prefs.library_cache, app.session.library_cache_prefs);
        assert_eq!(app.ui.prefs.library_cache.disk_mib, 256);

        let saved: crate::UiState = serde_json::from_value(serde_json::to_value(&app.ui).unwrap()).unwrap();
        let mut restored = MaterialCraftApp::headless(materialcraft_engine::sample_session(), saved);

        assert_eq!(restored.session.library_cache_prefs, app.session.library_cache_prefs);

        let reply = handle(&mut restored, &ctx, "ui.set", &json!({"prefs": {"libraryCache": {"diskMib": 32}}}));

        assert_eq!(reply["ok"], json!(true), "{reply}");

        restored.apply_prefs();

        assert_eq!(restored.session.library_cache_prefs.disk_mib, 32);
        assert_eq!(restored.session.library_cache_prefs.max_previews, 8000);

        let reply = handle(&mut restored, &ctx, "command.run", &json!({"id": "library.cache.clear"}));

        assert_eq!(reply["ok"], json!(true), "{reply}");
        assert_eq!(restored.session.library_cache_clear_epoch, 1);
    }

    #[test]
    fn ui_set_clamps_camera_zoom() {
        let mut app = app();
        let ctx = egui::Context::default();
        let r = handle(&mut app, &ctx, "ui.set", &json!({"graphCamera": {"zoom": 0.0}, "imageCamera": {"zoom": 0.0, "fit": false}}));
        assert_eq!(r["ok"], json!(true), "{r}");
        assert!(app.ui.graph_camera.zoom > 0.0);
        assert!(app.ui.image_camera.zoom > 0.0);
        let c = &app.ui.graph_camera;
        assert!((c.pan[0] + 100.0 / c.zoom).is_finite());
    }

    #[test]
    fn session_inspect_panic_returns_error_and_resets_cook_state() {
        let mut app = app();
        let ctx = egui::Context::default();
        app.session.preview_size = Some(64);
        app.session.cook();
        let valid_graph = app.session.graph;
        app.session.graph = app.session.graph.wrapping_add(1_000);
        app.session.dirty = true;
        let r = handle(&mut app, &ctx, "session.inspect", &json!({}));
        assert_eq!(r["ok"], json!(false), "{r}");
        assert!(!app.session.dirty, "cook state not reset after panic: dirty={}", app.session.dirty);
        app.session.graph = valid_graph;
        let r = handle(&mut app, &ctx, "session.inspect", &json!({}));
        assert_eq!(r["ok"], json!(true), "{r}");
    }
}
