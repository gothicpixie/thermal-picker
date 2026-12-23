//! Gives the Windows program its icon and name, and tells the code whether it is
//! for a phone.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rustc-check-cfg=cfg(phone)");
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if ["ios", "android"].contains(&system.as_str()) {
        println!("cargo:rustc-cfg=phone");
    }
    if system == "windows" {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "Thermal Picker")
            .set("FileDescription", "Thermal Picker")
            .compile()
            .expect("the icon could not be added");
    }
}
