use crate::{
    MaterialCraftApp,
    i18n::{tr, trf},
};
use craft_ui::contract::{Bind, Entry, Props as _, Show as _};
use craft_ui::pickers::{Select, SelectLook};
use egui::Ui;

pub(crate) const SIZES: [u32; 6] = [256, 512, 1024, 2048, 4096, 0];

pub(crate) fn label(size: u32) -> String {
    if size == 0 { tr("Full size").to_string() } else { trf("{size} px", &[("size", &size)]) }
}

pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let entries: Vec<Entry<u32>> = SIZES.iter().map(|&size| Entry::new(size, label(size))).collect();
    let current = app.session.preview_size.unwrap_or(0);
    let mut size = current;
    let _ = Select::new(tr("Preview resolution"), Bind::bound(&mut size), &entries).tooltip(tr("Preview size while editing")).look(SelectLook::Field).show(ui);
    if size != current {
        app.run("view.previewSize", serde_json::json!({"size": size}));
    }
}
