use embed_manifest::{embed_manifest, new_manifest};
fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // 默认清单：asInvoker（不提权）+ PerMonitorV2 DPI + UTF-8 + 长路径
        embed_manifest(new_manifest("DeskGlaze")).expect("manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
