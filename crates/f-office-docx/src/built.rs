//! The JSON files that the build script makes and the library embeds, compressed with zlib: the
//! profiles, the font environments and the font descriptions that Compatifont knows.

use std::io::Read as _;

use compatifont::Description;
use flate2::read::ZlibDecoder;

/// The file `$name` of the build's output folder, compressed; [`text`] gives its JSON.
macro_rules! built {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".zz"))
    };
}
pub(crate) use built;

/// The JSON of `file`, a file of [`built!`].
///
/// # Errors
///
/// Returns the decompression's error, which no file of the build script gives.
pub(crate) fn text(file: &[u8]) -> std::io::Result<String> {
    let mut json = String::new();
    ZlibDecoder::new(file).read_to_string(&mut json)?;
    Ok(json)
}

/// The descriptions of `compatifont::known()`, which the crate itself embeds as indented JSON
/// of 251 KB; none when they do not read, which the tests rule out.
pub(crate) fn known_descriptions() -> Vec<Description> {
    text(built!("known.json"))
        .ok()
        .and_then(|json| serde_json::from_str::<Vec<Description>>(&json).ok())
        .and_then(|known| {
            known
                .into_iter()
                .map(|description| description.checked().ok())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::known_descriptions;

    #[test]
    fn the_embedded_descriptions_are_those_of_compatifont() {
        let known = compatifont::known().unwrap();
        assert_ne!(known.len(), 0);
        assert_eq!(known_descriptions(), known);
    }
}
