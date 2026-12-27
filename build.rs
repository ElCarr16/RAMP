fn main() {
    println!("cargo:rerun-if-changed=assets/ramp.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/ramp.ico");
        res.set("ProductName", "RAMP");
        res.set("FileDescription", "RAMP — Rust Audiophile Music Player");
        res.set("OriginalFilename", "ramp.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Failed to embed Windows icon/metadata: {e}");
        }
    }
}
