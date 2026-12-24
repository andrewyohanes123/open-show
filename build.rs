//! Gives the Windows program its icon and version details.

fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/openshow.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("packaging/windows/openshow.ico")
        .set("ProductName", "OpenShow")
        .set("FileDescription", "OpenShow")
        .compile()
        .expect("cannot add the icon");
}
