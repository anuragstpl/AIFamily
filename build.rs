fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico").set("ProductName", "AI Family").set("FileDescription", "AI Family");
        if let Err(e) = r.compile() {
            println!("cargo:warning=no app icon: {e}");
        }
    }
}
