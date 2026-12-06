//! Embeds the translation catalogs as `$OUT_DIR/craft_i18n.rs` with craft-i18n-build: the app's own catalogs in
//! `locales/<locale>/materialcraft.tsv` always, merged with a craft-i18n checkout's when `CRAFT_I18N_DIR` names one
//! by an absolute path.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if let Err(error) = craft_i18n_build::Catalogs::new("materialcraft").app_dir("locales").write("craft_i18n.rs") {
        println!("cargo::error={error}");
    }
}
