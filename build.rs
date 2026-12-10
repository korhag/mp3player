#[path = "src/build_identity.rs"]
mod build_identity;

use std::path::PathBuf;

fn main() {
    for input in build_identity::INPUTS {
        println!("cargo:rerun-if-changed={input}");
    }
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let manifest = std::fs::read(root.join("Cargo.toml")).expect("read Soundkeep manifest");
    let fingerprint =
        build_identity::fingerprint(&root, &manifest).expect("identify Soundkeep build");
    println!("cargo:rustc-env=SOUNDKEEP_BUILD_FINGERPRINT={fingerprint}");

    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource
            .compile()
            .expect("embed Windows icon and version resource");
    }
}
