// Offline only. The host selects one binary distribution, never a source fallback.
use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=RYNT_SDK_DIR");
    let target = env::var("TARGET").unwrap();
    let profile = if env::var_os("CARGO_FEATURE_DEV").is_some() {
        "dev"
    } else {
        "runtime"
    };
    let (platform, folder, kind, file) = match target.as_str() {
        "aarch64-apple-darwin" => ("macos-arm64", "lib", "static", "librynt_v1.a"),
        "aarch64-unknown-linux-gnu" => ("linux-arm64-gnu", "lib", "static", "librynt_v1.a"),
        "aarch64-apple-ios" => (
            "ios-arm64",
            "Rynt.xcframework/ios-arm64",
            "static",
            "librynt_v1.a",
        ),
        "aarch64-apple-ios-sim" => (
            "ios-arm64",
            "Rynt.xcframework/ios-arm64-simulator",
            "static",
            "librynt_v1.a",
        ),
        "aarch64-linux-android" => (
            "android-arm64-v8a",
            "jni/arm64-v8a",
            "dylib",
            "librynt_v1.so",
        ),
        _ => panic!("RYNT v0.1.0 has no native Rust binary for {target}"),
    };
    let root = env::var_os("RYNT_SDK_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("native")
                .join(platform)
                .join(profile)
        });
    let id = format!("rynt-{}-{platform}-{profile}", env!("CARGO_PKG_VERSION"));
    let marker = root.join("SDK-ID");
    println!("cargo:rerun-if-changed={}", marker.display());
    let dir = root.join(folder);
    if std::fs::read_to_string(&marker).unwrap_or_default().trim() != id
        || !dir.join(file).is_file()
    {
        panic!("Expected {id} in {}. Use scripts/install.py with the matching SDK zip or set RYNT_SDK_DIR to its installed directory.", root.display());
    }
    println!("cargo:rerun-if-changed={}", dir.join(file).display());
    // The macOS distribution also carries a .dylib for C hosts. A direct
    // -l lookup (notably in cargo test) can prefer that file to the archive.
    // Give rustc a directory containing only the requested static library.
    let dir = if target == "aarch64-apple-darwin" {
        let staging = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("static");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::copy(dir.join(file), staging.join(file)).unwrap();
        staging
    } else {
        dir
    };
    println!(
        "cargo:rustc-link-search=native={}",
        dir.canonicalize().unwrap().display()
    );
    println!("cargo:rustc-link-lib={kind}=rynt_v1");
}
