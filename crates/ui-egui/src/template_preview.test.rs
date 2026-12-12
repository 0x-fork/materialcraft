use super::*;

#[test]
fn unchanged_template_skips_the_cook_after_reopening_and_changed_graph_renders_again() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Some(PreviewDiskCache::open(dir.path().to_owned(), PreviewCacheSettings::new(Default::default())));
    let template = || materialcraft_engine::samples::template("atomics", "t", 8).unwrap();
    let cancel = Cancel::new();
    let first = template_pixels(open(), template(), 8, &cancel, |graph| render_template(graph, 8, &cancel)).unwrap();

    let warm = template_pixels(open(), template(), 8, &cancel, |_| panic!("unexpected warm render")).unwrap();
    assert_eq!(warm, first);

    let mut changed = template();
    changed.seed += 1;
    let replacement: Vec<u8> = first.iter().map(|byte| !byte).collect();
    let updated = template_pixels(open(), changed, 8, &cancel, |_| Some(replacement.clone())).unwrap();
    assert_eq!(updated, replacement);
    assert_eq!(template_pixels(open(), template(), 8, &cancel, |_| panic!("unchanged entry lost")), Some(first));
}
