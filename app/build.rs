fn main() {
    println!("cargo:rerun-if-changed=assets/logo/hollow.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    winresource::WindowsResource::new().set_icon("assets/logo/hollow.ico").compile().expect("icon resource");
}
