use std::env;
use std::path::Path;

#[path = "build_freq_table.rs"]
mod build_freq_table;
#[path = "src/substrate/word_hash.rs"]
mod word_hash;

/// Writes the spelling words grouped by bucket, one per line, and where each bucket starts.
fn write_dictionary(words: &Path, out_dir: &Path) -> std::io::Result<()> {
    let text = std::fs::read_to_string(words)?;
    let mut buckets = vec![String::new(); word_hash::BUCKETS];
    for word in text.lines() {
        let bucket = &mut buckets[word_hash::bucket(word.as_bytes())];
        bucket.push_str(word);
        bucket.push('\n');
    }
    let mut starts = Vec::new();
    let mut start = 0u32;
    for bucket in &buckets {
        starts.extend(start.to_le_bytes());
        start += bucket.len() as u32;
    }
    starts.extend(start.to_le_bytes());
    std::fs::write(out_dir.join("spelling_words.txt"), buckets.concat())?;
    std::fs::write(out_dir.join("spelling_starts.bin"), starts)
}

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

    let words = Path::new(&manifest_dir).join("src/substrate/spelling_words.txt");
    println!("cargo:rerun-if-changed=src/substrate/spelling_words.txt");
    println!("cargo:rerun-if-changed=src/substrate/word_hash.rs");
    if let Err(error) = write_dictionary(&words, Path::new(&out_dir)) {
        panic!("spelling dictionary generation failed: {error}");
    }
}
