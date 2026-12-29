//! Turns each target profile of `profiles/`, each font environment of `profiles/fonts/` and the
//! font descriptions that Compatifont knows into JSON compressed with zlib in the build's output
//! folder, which the library inflates and reads with serde (`src/built.rs`), so that it carries
//! no TOML reader and holds about an eighth of the text. A font environment's file is named
//! `fonts-<target>.json.zz`, and the descriptions' `known.json.zz`.

use std::io::Write as _;
use std::path::Path;

use flate2::{Compression, write::ZlibEncoder};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = Path::new("profiles");
    println!("cargo::rerun-if-changed={}", folder.display());
    let out = std::env::var_os("OUT_DIR").ok_or("cargo sets OUT_DIR")?;
    let out = Path::new(&out);
    for (folder, prefix) in [(folder.to_owned(), ""), (folder.join("fonts"), "fonts-")] {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            let Some(name) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".toml"))
            else {
                continue;
            };
            let table: toml::Table = toml::from_str(&std::fs::read_to_string(&path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            write(&out.join(format!("{prefix}{name}.json.zz")), &table)?;
        }
    }
    let known = compatifont::known().map_err(|error| error.to_string())?;
    write(&out.join("known.json.zz"), &known)
}

/// Writes the JSON of `value`, compressed, to `path`.
fn write(path: &Path, value: &impl serde::Serialize) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&serde_json::to_vec(value)?)?;
    std::fs::write(path, encoder.finish()?)?;
    Ok(())
}
