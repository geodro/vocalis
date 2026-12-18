//! Puts the icon and version into the Windows executable.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("data/icons/vocalis.ico")
            .set("ProductName", "Vocalis")
            .compile()
            .expect("cannot embed the Windows resources");
    }
}
