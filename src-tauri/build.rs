fn main() {
    // tauri-build embeds the icon but does not watch it, so a new icon would
    // otherwise leave the exe with the old one.
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    tauri_build::build()
}
