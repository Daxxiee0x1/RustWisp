fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=assets/rustwisp.ico");
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/rustwisp.ico");
        res.set("ProductName", "RustWisp");
        res.set(
            "FileDescription",
            "RustWisp - Native Rust Desktop Messenger",
        );
        res.set("OriginalFilename", "rustwisp.exe");
        res.set("InternalName", "rustwisp");
        res.compile().expect("Could not embed Windows executable metadata");
    }
}
