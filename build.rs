use std::env;
use std::path::Path;

#[path = "build_freq_table.rs"]
mod build_freq_table;

fn main() {
    #[cfg(feature = "node-api")]
    {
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

    println!("cargo:rerun-if-changed=src/substrate/freq_data.txt");
    println!("cargo:rerun-if-changed=build_freq_table.rs");

    let out_dir = env::var("OUT_DIR").unwrap();
    let dest_path = Path::new(&out_dir).join("freq_table.rs");
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let freq_path = Path::new(&manifest_dir).join("src/substrate/freq_data.txt");
    if let Err(message) = build_freq_table::generate(
        &freq_path,
        &dest_path,
        build_freq_table::EXPECTED_MIN_ENTRIES,
    ) {
        panic!("frequency table generation failed: {message}");
    }
}
