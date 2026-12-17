/// A button at the end of the 3D view's title row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TitleButton {
    Float,
    Maximize,
    Close,
}

impl TitleButton {
    /// Each button in order, with its icon and its name.
    pub(super) const ALL: [(Self, &'static str, &'static str); 3] =
        [(Self::Float, "picture-in-picture-bold", "Float view"), (Self::Maximize, "selection-all-bold", "Maximize view"), (Self::Close, "close", "Close view")];
}
