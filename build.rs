fn main() {
    println!("cargo:rerun-if-changed=assets/gw.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/gw.ico")
            .compile()
            .expect("failed to embed Windows app icon");
    }
}
