//! The app's own icon set: the glyphs the app shows that the framework catalog has no meaning for. Each is Phosphor's
//! SVG (MIT, `assets/icons/phosphor/LICENSE.txt`), named by its Phosphor file name, which no catalog meaning uses, so
//! none is refused at registration; the few Phosphor has no drawing for are our own.

use craft_ui::primitives::{AppIcons, register_app_icons};

/// The icons of the set, each its name and the SVG compiled into the binary: Phosphor's, then our own.
macro_rules! icons {
    ([$($name:literal),* $(,)?], [$($own:literal),* $(,)?]) => {
        &[
            $(($name, include_bytes!(concat!("../../../assets/icons/phosphor/", $name, ".svg"))),)*
            $(($own, include_bytes!(concat!("../../../assets/icons/", $own, ".svg"))),)*
        ]
    };
}

/// The app's icons, drawn as drawn (Phosphor is a fill set).
pub(crate) static APP_ICONS: AppIcons = AppIcons::new(
    "materialcraft",
    None,
    icons!(
        [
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
            // The 3D view's tool strip, bars and title buttons: solid and bold weights
            "tree-view-fill",
            "cursor-fill",
            "video-camera-fill",
            "image-fill",
            "lightbulb-fill",
            "gear-bold",
            "gradient-fill",
            "subtract-fill",
            "seal-bold",
            "vector-three-bold",
            "chart-bar-fill",
            "caret-double-right-bold",
            "stack-fill",
            "picture-in-picture-bold",
            "selection-all-bold",
        ],
        ["ball-on-ground", "wire-quad", "boxed-cube", "clear-cube", "floor-grid", "color-layers"]
    ),
);

/// Registers the app's icons once, before the first pass.
pub(crate) fn register() {
    register_app_icons(&APP_ICONS);
}
