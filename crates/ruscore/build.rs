//! Puts the app icon in the Windows program file, for Explorer and shortcuts.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "RuScore");
        resource.set("FileDescription", "RuScore");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=the program file has no icon: {error}");
        }
    }
}
