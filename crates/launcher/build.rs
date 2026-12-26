fn main() {
    slint_build::compile("ui/ventana.slint").unwrap();
    println!("cargo:rerun-if-changed=../../configuracion.json");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("ui/img/icono.ico");
        r.set("ProductName", "Zazalauncher");
        r.set("FileDescription", "Zazalauncher");
        r.compile().unwrap();
    }
}
