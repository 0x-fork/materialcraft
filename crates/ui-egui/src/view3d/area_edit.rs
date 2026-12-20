use craft_theme::{ModelValues, Srgba};

#[derive(Clone, Copy)]
pub(super) struct AreaEdit {
    pub(super) values: ModelValues,
    pub(super) before: Srgba,
    pub(super) after: Srgba,
}
