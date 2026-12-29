//! Compresses each file of `data/` with zlib into the build's output folder, under its own name
//! with `.zz` after it: the patterns and the word lists are text of about four times that size,
//! which every program and WebAssembly module that hyphenates would otherwise hold.

use std::io::Write as _;
use std::path::Path;

use flate2::{Compression, write::ZlibEncoder};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = Path::new("data");
    println!("cargo::rerun-if-changed={}", folder.display());
    let out = std::env::var_os("OUT_DIR").ok_or("cargo sets OUT_DIR")?;
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&std::fs::read(&path)?)?;
        std::fs::write(
            Path::new(&out).join(format!("{name}.zz")),
            encoder.finish()?,
        )?;
    }
    Ok(())
}
