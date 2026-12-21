// Op Windows het Nightgazer-icoon en de naam in Nightgazer.exe (en de doorstarter nachtwacht.exe) zetten.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../../packaging/nightgazer.ico");
        res.set("ProductName", "Nightgazer");
        res.set("FileDescription", "Nightgazer");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icoon niet ingebouwd: {e}");
        }
    }
}
