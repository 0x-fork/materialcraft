use crate::gesture::{Button, Pointer};
use craft_keymap::Mods;

/// Keep the physical chord through the release. Graph widgets see a primary button for
/// node operations, including when the user assigned a different physical button.
#[derive(Default)]
pub(crate) struct Press {
    pub input: Option<Pointer>,
    pub(super) capture: Option<(Button, bool)>,
}

impl Press {
    pub(crate) fn graph_input(&self, mods: Mods) -> Pointer {
        self.input.unwrap_or(Pointer { button: Button::Left, key: None, mods })
    }
}
