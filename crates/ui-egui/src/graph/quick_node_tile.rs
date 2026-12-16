use craft_ui::runtime::commands::CommandRef;

/// One button of the strip: its icon, command and name, with its tone and ink when it adds a node.
pub(super) struct QuickNodeTile {
    pub(super) icon: &'static str,
    pub(super) command: CommandRef,
    pub(super) label: Option<&'static str>,
    pub(super) tone: Option<(craft_theme::Rgba, craft_theme::Rgba)>,
}
