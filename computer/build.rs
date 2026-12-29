// Monocypher, the same copy the console uses: provides Elligator 2 for pairing.
fn main() {
    println!("cargo:rerun-if-changed=../playdate/src/monocypher.c");
    println!("cargo:rerun-if-changed=../bridge.txt");
    cc::Build::new().file("../playdate/src/monocypher.c").opt_level(2).compile("monocypher");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new().set_icon("../packaging/orbot.ico").compile().expect("Windows icon");
    }
}
