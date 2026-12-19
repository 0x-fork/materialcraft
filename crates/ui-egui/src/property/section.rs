use craft_ui::contract::ShowContainer as _;
use craft_ui::runtime::memory::SaveKey;
use craft_ui::sections::{HeaderStrength, Section};
use egui::Ui;

/// A collapsible section that starts open. The open state is remembered per section kind (`id`), not per target.
/// `title` arrives translated.
pub(crate) fn section(ui: &mut Ui, id: &str, title: &str, body: impl FnMut(&mut Ui)) {
    shown(ui, id, title, true, body);
}

/// A section that starts closed; otherwise as `section`.
pub(crate) fn section_closed(ui: &mut Ui, id: &str, title: &str, body: impl FnMut(&mut Ui)) {
    shown(ui, id, title, false, body);
}

fn shown(ui: &mut Ui, id: &str, title: &str, open: bool, mut body: impl FnMut(&mut Ui)) {
    let _ = band(id, title, open).show(ui, |ui, _| body(ui));
}

fn band<'a>(id: &str, title: &str, open: bool) -> Section<'a> {
    Section::new(title.to_owned()).strength(HeaderStrength::Band).initially_open(open).remember(SaveKey::named(format!("materialcraft.properties.{id}")))
}

/// Use the same section header and saved state for sections with trailing actions.
pub(super) fn with_controls(ui: &mut Ui, id: &str, title: &str, mut controls: impl FnMut(&mut Ui), mut body: impl FnMut(&mut Ui)) {
    let _ = band(id, title, true).controls(|ui, _| controls(ui)).show(ui, |ui, _| body(ui));
}

pub(super) fn with_add(ui: &mut Ui, id: &str, title: &str, action: &str, body: impl FnMut(&mut Ui)) -> bool {
    use craft_ui::contract::{Props as _, Show as _};
    let mut add = false;
    with_controls(
        ui,
        id,
        title,
        |ui| {
            add |= craft_ui::buttons::IconButton::new(craft_ui::primitives::IconSpec::svg(craft_behavior::IconId::new("plus")))
                .size(craft_theme::ControlSize::Sm)
                .label(action.to_owned())
                .show(ui)
                .clicked();
        },
        body,
    );
    add
}
