//! Puts the icon and the version into the Windows programs.

fn main() {
    println!("cargo:rerun-if-changed=../assets/kovan.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut about = winresource::WindowsResource::new();
        about
            .set_icon("../assets/kovan.ico")
            .set("ProductName", "Kovan")
            .set("FileDescription", "Kovan's voice")
            .set("LegalCopyright", "Murat H. Unsal, AGPL-3.0-or-later");
        about.compile().expect("the icon could not be put into the program");
    }
}
