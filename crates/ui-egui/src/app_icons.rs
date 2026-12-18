//! The app's own icon set: the glyphs the app shows that the framework catalog has no meaning for. Each is Phosphor's
//! SVG (MIT, `assets/icons/phosphor/LICENSE.txt`), named by its Phosphor file name, which no catalog meaning uses, so
//! none is refused at registration; the few Phosphor has no drawing for are our own.

use craft_ui::primitives::{AppIcons, register_app_icons};

/// One icon of the set: its Phosphor name and the SVG compiled into the binary.
macro_rules! phosphor {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../assets/icons/phosphor/", $name, ".svg")))),*]
    };
}

/// The app's icons, drawn as drawn (Phosphor is a fill set).
pub(crate) static APP_ICONS: AppIcons = AppIcons::new(
    "materialcraft",
    None,
    phosphor![
        "flow-arrow",
        "function",
        "dice-five",
        "checkerboard",
        "circle-half-tilt",
        "bounding-box",
        "sphere",
        "cursor-click",
        "wrench",
        "cube-transparent",
        "cloud-rain",
        "toolbox",
        "path",
        "math-operations",
        "wave-sine",
        "globe-hemisphere-west",
        "hash",
        "dot-outline",
        "sign-in",
        "tree-structure",
        "equals",
        "tree-view",
        "video-camera",
        "lightbulb",
        "sun-horizon",
        "mountains",
        "vector-three",
        "lightbulb-filament",
        "package",
        "corners-out",
        "columns",
        "rows",
        "map-pin",
        "shuffle",
        "wind",
        "arrows-out-line-horizontal",
        "code",
        "waves",
        "sign-out",
        // The graph toolbar's: solid and bold weights, which read on its coloured buttons
        "checkerboard-fill",
        "wave-sine-bold",
        "squares-four-fill",
        "shuffle-bold",
        "drop-half-fill",
        "subtract-square-fill",
        "chart-line-bold",
        "chart-bar-fill",
        "circle-half-tilt-fill",
        "gradient-bold",
        "arrow-square-down-fill",
        "waves-bold",
        "arrow-square-up-right-bold",
        "bounding-box-bold",
        "sphere-fill",
        "image-bold",
        "text-a-underline-bold",
        "bezier-curve-fill",
        "paint-bucket-fill",
        "stamp-fill",
        "drop-fill",
        "wind-bold",
        "triangle-fill",
        "ruler-bold",
        "palette-fill",
        "circle-half-fill",
        "hash-bold",
        "sign-out-bold",
        "corners-out-bold",
        "camera-fill",
        "info-bold",
        "flow-arrow-bold",
        "tree-structure-fill",
        "resize-fill",
        "line-segment-bold",
        "timer-bold",
        "wrench-fill",
        "image-square-fill",
        "broom-fill",
        "hash-straight-bold",
        "funnel-fill",
        "list-bold",
        "caret-double-right-bold",
        "caret-down-bold",
    ],
);

/// The icons drawn for MaterialCraft itself, where Phosphor has none.
static OWN_ICONS: AppIcons = AppIcons::new("materialcraft-own", None, &[("zoom-one", include_bytes!("../../../assets/icons/zoom-one.svg"))]);

/// Registers the app's icons once, before the first pass.
pub(crate) fn register() {
    register_app_icons(&APP_ICONS);
    register_app_icons(&OWN_ICONS);
}
