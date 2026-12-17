// Op Windows het uil-icoon in nachtwacht.exe zetten.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../../packaging/nachtwacht.ico");
        res.set("ProductName", "Nachtwacht");
        res.set("FileDescription", "Nachtwacht");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icoon niet ingebouwd: {e}");
        }
    }
}
