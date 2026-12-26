// Monocypher, la misma copia que usa la consola: aporta Elligator 2 para el emparejamiento.
fn main() {
    println!("cargo:rerun-if-changed=../playdate/src/monocypher.c");
    println!("cargo:rerun-if-changed=../puente.txt");
    cc::Build::new().file("../playdate/src/monocypher.c").opt_level(2).compile("monocypher");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new().set_icon("../paquetes/orbot.ico").compile().expect("icono de Windows");
    }
}
