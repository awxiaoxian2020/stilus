fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    println!("cargo:rerun-if-changed=assets/icons/stilus.ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icons/stilus.ico");
    res.set("ProductName", "Stilus");
    res.set(
        "FileDescription",
        "Stilus - a fast Markdown editor built in pure Rust",
    );
    res.set("CompanyName", "Stilus contributors");
    res.set("LegalCopyright", "Copyright (C) 2026 Stilus contributors");
    res.set("OriginalFilename", "stilus.exe");

    if let Err(err) = res.compile() {
        let host = std::env::var("HOST").unwrap_or_default();
        if host.contains("windows") {
            panic!("failed to embed Windows resources: {err}");
        }
        println!("cargo:warning=could not embed Windows resources: {err}");
    }
}
