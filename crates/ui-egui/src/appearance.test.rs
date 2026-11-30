use craft_theme::AppSizes;

/// A path or value the framework rejects makes the app's metrics fall back to the size set's without a word at run
/// time; this fails instead.
#[test]
fn app_sizes_parse() {
    let sizes = AppSizes::parse(include_bytes!("sizes.json")).expect("sizes.json is a valid size block");
    assert!(!sizes.is_empty());
}
