//! Embeds the Windows icon and version metadata into the executable.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    #[cfg(windows)]
    {
        let mut resource = winres::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "NES Core");
        resource.set("FileDescription", "NES Core — NES/Famicom emulator");
        resource.set("LegalCopyright", "MIT licensed");
        if let Err(error) = resource.compile() {
            // A missing resource compiler should not stop the build; the icon
            // is cosmetic and the app still runs without it.
            println!("cargo:warning=could not embed the Windows icon: {error}");
        }
    }
}
