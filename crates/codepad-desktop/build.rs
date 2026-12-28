fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=codepad.rc");
        println!("cargo:rerun-if-changed=../../assets/icon.ico");
        let version = [
            concat!("VERSION_MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
            concat!("VERSION_MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
            concat!("VERSION_PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
        ];
        embed_resource::compile("codepad.rc", version)
            .manifest_required()
            .expect("Could not embed CodePad's Windows icon and version");
    }
}
