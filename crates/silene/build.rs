//! Gives the Windows programs their icon and their description.

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/icons/silene.ico");
    println!("cargo:rerun-if-env-changed=SILENE_BUILD_VERSION");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../packaging/icons/silene.ico")
            .set("ProductName", "Silene")
            .set("FileDescription", "Silene");
        if let Ok(version) = std::env::var("SILENE_BUILD_VERSION") {
            resource
                .set("ProductVersion", &version)
                .set("FileVersion", &version);
        }
        if let Err(error) = resource.compile() {
            println!("cargo:warning={error}");
        }
    }
}
