fn main() {
    // Cargo otherwise embeds the producer's absolute build path as LC_ID_DYLIB.
    if std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/librynt_v1.dylib");
    }
}
