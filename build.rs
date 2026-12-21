fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/icons/rustym.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/rustym.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the app icon: {e}");
        }
    }
}
