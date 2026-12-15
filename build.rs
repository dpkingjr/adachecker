//! On Windows, builds the app icon and version details into the .exe.

fn main() {
    println!("cargo:rerun-if-changed=assets/windows/adachecker.ico");
    // Build scripts run on the build machine: check the target, not `cfg(windows)`.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/windows/adachecker.ico");
        res.set("ProductName", "ADA Checker");
        res.set("FileDescription", "ADA Checker: web accessibility tools");
        if let Err(e) = res.compile() {
            panic!("Could not build the Windows icon and version resource: {e}");
        }
    }
}
