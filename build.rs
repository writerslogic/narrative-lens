fn main() {
    #[cfg(feature = "node-api")]
    {
        use std::env;
        napi_build::setup();
        if env::var("PROFILE").as_deref() == Ok("release") {
            match env::var("CARGO_CFG_TARGET_OS").as_deref() {
                Ok("macos") => {
                    println!(
                        "cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/narrative-lens.node"
                    );
                    println!("cargo:rustc-cdylib-link-arg=-Wl,-S");
                }
                Ok("linux") => println!("cargo:rustc-cdylib-link-arg=-Wl,--strip-debug"),
                _ => {}
            }
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}
