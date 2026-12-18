fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("assets/icon.ico", "1");
        res.set("ProductName", "WindowsDSPA");
        res.set(
            "FileDescription",
            "WindowsDSPA — Proportional Multi-Monitor Cursor Crossing",
        );
        res.set("OriginalFilename", "WindowsDSPA.exe");
        res.set("InternalName", "WindowsDSPA");
        res.set("LegalCopyright", "MIT License");
        res.compile().expect("failed to compile Windows resources");
    }
}
