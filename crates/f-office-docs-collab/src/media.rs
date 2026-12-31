//! The pictures of the shared document (**Shared picture**). The shared document names a picture
//! by the SHA-256 of its bytes, its extension and its size, so that no update carries the bytes:
//! the host of the copy that brings a picture stores them beside the room, and a copy that lacks
//! them fetches them there by the hash. Until they come, the copy shows a gray picture that says
//! in itself which one it stands for. The pictures of the document's first version need no name:
//! every copy has their bytes, and the markup keeps the IDs that the file gives them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use f_office::ImageFormat;
use f_office::transaction::{NodeKey, ObjectFile, PictureFile, SourceDocument};
use sha2::{Digest as _, Sha256};

/// The start of the name of a shared picture in the markup of a drawing, where a file has the ID
/// of a relationship.
const NAME: &str = "fo-media:";

/// The separator of the parts of a name.
const NAME_SEPARATOR: char = '.';

/// The number of the characters of a hash in hexadecimal digits.
const HASH_LENGTH: usize = 64;

/// The most characters of the extension of a picture's name.
const EXTENSION_LENGTH: usize = 8;

/// The extensions of pictures with their media types.
const TYPES: [(&str, &str); 11] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("bmp", "image/bmp"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("emf", "image/x-emf"),
    ("wmf", "image/x-wmf"),
];

/// What the shared document says of a picture whose bytes it does not hold (**Media name**).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub struct MediaName {
    /// The SHA-256 of its bytes, in lowercase hexadecimal digits.
    pub sha256: String,
    /// The extension of its file, such as `png`.
    pub extension: String,
    /// The number of its bytes.
    pub size: u64,
}

impl MediaName {
    /// The name of the bytes `bytes` of a file of the extension `extension`, which counts only for
    /// bytes that do not say their format, so that the same picture has one name in every copy.
    fn of(bytes: &[u8], extension: &str) -> Self {
        let own = format_of(bytes);
        let mut extension = own.unwrap_or(extension).to_ascii_lowercase();
        if !is_extension(&extension) {
            "bin".clone_into(&mut extension);
        }
        Self {
            sha256: hash_of(bytes),
            extension,
            size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        }
    }

    /// The media type that its extension names.
    #[must_use]
    pub fn content_type(&self) -> &'static str {
        TYPES
            .iter()
            .find(|(extension, _)| *extension == self.extension)
            .map_or("application/octet-stream", |(_, name)| name)
    }

    /// The name in the text `text`, when it is one.
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix(NAME)?.split(NAME_SEPARATOR);
        let (sha256, extension, size) = (parts.next()?, parts.next()?, parts.next()?);
        let is_hash = sha256.len() == HASH_LENGTH
            && sha256
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        let is_size = size.bytes().all(|byte| byte.is_ascii_digit());
        if !is_hash || !is_size || !is_extension(extension) || parts.next().is_some() {
            return None;
        }
        Some(Self {
            sha256: sha256.to_owned(),
            extension: extension.to_owned(),
            size: size.parse().ok()?,
        })
    }
}

impl fmt::Display for MediaName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            sha256,
            extension,
            size,
        } = self;
        write!(
            f,
            "{NAME}{sha256}{NAME_SEPARATOR}{extension}{NAME_SEPARATOR}{size}"
        )
    }
}

/// The extension of the format that the bytes `bytes` of a picture say.
fn format_of(bytes: &[u8]) -> Option<&'static str> {
    Some(match ImageFormat::detect(bytes) {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Emf => "emf",
        ImageFormat::Wmf => "wmf",
        ImageFormat::Svg => "svg",
        _ if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "webp",
        _ => return None,
    })
}

/// Whether `text` is the extension of a picture's file.
fn is_extension(text: &str) -> bool {
    (1..=EXTENSION_LENGTH).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// The SHA-256 of `bytes` in lowercase hexadecimal digits.
fn hash_of(bytes: &[u8]) -> String {
    use fmt::Write as _;
    let mut text = String::with_capacity(HASH_LENGTH);
    for byte in Sha256::digest(bytes) {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// A picture that this copy brought into the shared document, for the host to store under its
/// hash (**Media file**).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaFile {
    /// What the shared document says of it.
    pub name: MediaName,
    /// Its bytes.
    pub data: Arc<[u8]>,
}

/// The pictures that a copy has the bytes of.
#[derive(Default)]
struct Shelf {
    /// The bytes by their hashes.
    files: HashMap<String, Arc<[u8]>>,
    /// The pictures that this copy brought and that the host did not take yet.
    fresh: Vec<MediaName>,
    /// The pictures that a drawing of this copy waits for.
    wanted: BTreeSet<MediaName>,
    /// Whether the bytes of a picture that a drawing waits for came, which it does not show yet.
    arrived: bool,
    /// The names of the files that an edit added to the package, by the names of their parts,
    /// each with the bytes that it had: a part's name may come to hold others after an undo.
    named: HashMap<String, (Arc<[u8]>, MediaName)>,
}

/// The pictures of one copy of the shared document, which its document and its bridges share.
#[derive(Clone, Default)]
pub(crate) struct Media(Arc<Mutex<Shelf>>);

impl fmt::Debug for Media {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Media")
            .field("files", &self.shelf().files.len())
            .finish_non_exhaustive()
    }
}

/// The pictures of the first version that keep the IDs of the file: the name of each file by the
/// name of the part whose relationship names it and the relationship's ID.
pub(crate) type FirstPictures = BTreeMap<(String, String), String>;

/// The pictures of the first version `source`.
pub(crate) fn first_pictures(source: &SourceDocument) -> FirstPictures {
    let mut found = FirstPictures::new();
    for drawing in source.drawings() {
        let owner = source.part_name(drawing);
        for PictureFile { id, part, .. } in source.picture_files(drawing) {
            found.insert((owner.to_owned(), id), part);
        }
    }
    found
}

/// Those of the pictures `first` of the first version `was` that the file of `source`, which an
/// agent wrote, names as the first version does and with the same bytes.
pub(crate) fn kept_pictures(
    first: &FirstPictures,
    was: &SourceDocument,
    source: &SourceDocument,
) -> FirstPictures {
    let mut same: HashMap<&str, bool> = HashMap::new();
    first
        .iter()
        .filter(|(_, part)| {
            *same.entry(part).or_insert_with(|| {
                let held = source.picture_bytes(part);
                held.is_some() && held == was.picture_bytes(part)
            })
        })
        .map(|(name, part)| (name.clone(), part.clone()))
        .collect()
}

impl Media {
    fn shelf(&self) -> MutexGuard<'_, Shelf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The markup `markup` of the drawing `drawing` of `source` as the shared document holds it:
    /// each picture by its name, but those of `first`, which keep their IDs.
    pub(crate) fn shared_markup(
        &self,
        (source, first): (&SourceDocument, &FirstPictures),
        drawing: NodeKey,
        markup: &str,
    ) -> String {
        let files = source.picture_files(drawing);
        if files.is_empty() {
            return markup.to_owned();
        }
        let owner = source.part_name(drawing);
        let names: HashMap<&str, String> = files
            .iter()
            .filter(|file| {
                let name = (owner.to_owned(), file.id.clone());
                file.added || first.get(&name) != Some(&file.part)
            })
            .filter_map(|file| Some((file.id.as_str(), self.name_of(source, file)?.to_string())))
            .collect();
        with_ids(markup, |id| names.get(id).cloned())
    }

    /// The name of the picture `file` of `source`: of the one that it stands for while its bytes
    /// are to come, or of its own bytes, which the copy then has and the host is to store.
    fn name_of(&self, source: &SourceDocument, file: &PictureFile) -> Option<MediaName> {
        let bytes = source.picture_bytes(&file.part)?;
        let mut held = self.shelf();
        if let Some((known, name)) = held.named.get(&file.part)
            && Arc::ptr_eq(known, &bytes)
        {
            return Some(name.clone());
        }
        let name = stand_in_name(&bytes).unwrap_or_else(|| {
            let extension = file.part.rsplit('.').next().unwrap_or("");
            let name = MediaName::of(&bytes, extension);
            if !held.files.contains_key(&name.sha256) {
                held.files.insert(name.sha256.clone(), Arc::clone(&bytes));
                held.fresh.push(name.clone());
            }
            name
        });
        held.named.insert(file.part.clone(), (bytes, name.clone()));
        Some(name)
    }

    /// The files of the shared pictures that `markup` names, each by its name: a gray picture for
    /// one whose bytes this copy waits for.
    pub(crate) fn files_of(&self, markup: &str) -> Vec<ObjectFile> {
        let mut held = self.shelf();
        names_in(markup)
            .into_iter()
            .map(|name| {
                if let Some(data) = held.files.get(&name.sha256) {
                    return ObjectFile::new(
                        name.to_string(),
                        name.extension.clone(),
                        Arc::clone(data),
                    );
                }
                let text = name.to_string();
                let (extension, data) = if name.extension == "svg" {
                    ("svg", svg_stand_in(&text))
                } else {
                    ("png", png_stand_in(&text))
                };
                held.wanted.insert(name);
                ObjectFile::new(text, extension.to_owned(), Arc::from(data))
            })
            .collect()
    }

    /// The bytes of the picture `name`, once this copy has them.
    pub(crate) fn bytes(&self, name: &MediaName) -> Option<Arc<[u8]>> {
        self.shelf().files.get(&name.sha256).cloned()
    }

    /// Takes the bytes `bytes` of a picture that the host stored, and gives whether a drawing of
    /// the copy waited for them.
    pub(crate) fn add(&self, bytes: &[u8]) -> bool {
        let hash = hash_of(bytes);
        let mut held = self.shelf();
        let count = held.wanted.len();
        held.wanted.retain(|name| name.sha256 != hash);
        let waited = held.wanted.len() < count;
        held.files.entry(hash).or_insert_with(|| Arc::from(bytes));
        held.arrived |= waited;
        waited
    }

    /// Whether the bytes of a picture that a drawing waits for came since the last
    /// [`Self::take_arrived`].
    pub(crate) fn has_arrived(&self) -> bool {
        self.shelf().arrived
    }

    /// [`Self::has_arrived`], which then says no until other bytes come.
    pub(crate) fn take_arrived(&self) -> bool {
        std::mem::take(&mut self.shelf().arrived)
    }

    /// The pictures that a drawing of the copy waits for.
    pub(crate) fn wanted(&self) -> Vec<MediaName> {
        self.shelf().wanted.iter().cloned().collect()
    }

    /// The number of the pictures that this copy brought and that the host did not take yet, for
    /// [`Self::forget_since`].
    pub(crate) fn fresh(&self) -> usize {
        self.shelf().fresh.len()
    }

    /// Takes the pictures after the first `count` of [`Self::fresh`] back: those of an edit that the
    /// shared document did not take.
    pub(crate) fn forget_since(&self, count: usize) {
        let mut held = self.shelf();
        let kept = held.fresh.len().min(count);
        for name in held.fresh.split_off(kept) {
            held.files.remove(&name.sha256);
        }
    }

    /// The pictures that this copy brought since the last call.
    pub(crate) fn take_fresh(&self) -> Vec<MediaFile> {
        let mut held = self.shelf();
        std::mem::take(&mut held.fresh)
            .into_iter()
            .filter_map(|name| {
                let data = Arc::clone(held.files.get(&name.sha256)?);
                Some(MediaFile { name, data })
            })
            .collect()
    }
}

/// The attribute by which the markup of a drawing names a picture, after its prefix.
const EMBED: &str = ":embed=";

/// The markup `markup` with each ID by which it names a picture replaced by what `new` gives for
/// it, if it gives something.
fn with_ids(markup: &str, new: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(at) = rest.find(EMBED) {
        let (before, after) = rest.split_at(at + EMBED.len());
        out.push_str(before);
        rest = after;
        let Some(quote) = after.chars().next().filter(|ch| matches!(ch, '"' | '\'')) else {
            continue;
        };
        let Some((id, _)) = after.get(1..).and_then(|after| after.split_once(quote)) else {
            continue;
        };
        if let Some(new) = new(id) {
            out.push(quote);
            out.push_str(&new);
            rest = after.get(1 + id.len()..).unwrap_or("");
        }
    }
    out.push_str(rest);
    out
}

/// The shared pictures that `markup` names, each once.
pub(crate) fn names_in(markup: &str) -> Vec<MediaName> {
    let found = std::cell::RefCell::new(Vec::new());
    if markup.contains(NAME) {
        with_ids(markup, |id| {
            let name = MediaName::parse(id)?;
            let mut found = found.borrow_mut();
            if !found.contains(&name) {
                found.push(name);
            }
            None
        });
    }
    found.into_inner()
}

/// The start of a PNG file of one light gray pixel, through its header.
pub(crate) const PNG_START: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3A, 0x7E, 0x9B, 0x55,
];

/// The pixel, a zlib stream of one stored block with the filter byte 0 and the gray 0xE8.
const PNG_PIXEL: &[u8] = &[
    0x78, 0x01, 0x01, 0x02, 0x00, 0xFD, 0xFF, 0x00, 0xE8, 0x00, 0xEA, 0x00, 0xE9,
];

/// The keyword of the text of a stand-in that names the picture that it stands for.
const KEYWORD: &str = "f-office-media";

/// The checksum of a chunk of a PNG file (ISO 3309), of its type and its data.
fn checksum(bytes: &[u8]) -> u32 {
    const POLYNOMIAL: u32 = 0xEDB8_8320;
    !bytes.iter().fold(u32::MAX, |sum, byte| {
        (0..u8::BITS).fold(sum ^ u32::from(*byte), |sum, _| {
            (sum >> 1) ^ (POLYNOMIAL * (sum & 1))
        })
    })
}

/// Writes the chunk `kind` with the data `data` of a PNG file to `out`.
pub(crate) fn push_chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).unwrap_or(0);
    out.extend(length.to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let sum = checksum(out.get(start..).unwrap_or_default());
    out.extend(sum.to_be_bytes());
}

/// The gray picture that stands for the shared picture `name` while its bytes are to come: a PNG
/// file of one pixel whose text says the name.
fn png_stand_in(name: &str) -> Vec<u8> {
    let mut out = PNG_START.to_vec();
    push_chunk(&mut out, *b"tEXt", format!("{KEYWORD}\0{name}").as_bytes());
    push_chunk(&mut out, *b"IDAT", PNG_PIXEL);
    push_chunk(&mut out, *b"IEND", &[]);
    out
}

/// The gray picture that stands for the shared SVG picture `name`.
fn svg_stand_in(name: &str) -> Vec<u8> {
    format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1" preserveAspectRatio="none">"#,
            r#"<!--{}:{}--><rect width="1" height="1" fill="{}"/></svg>"#,
        ),
        KEYWORD, name, "#e8e8e8"
    )
    .into_bytes()
}

/// The name of the shared picture that the picture `bytes` stands for, when it is a stand-in.
pub(crate) fn stand_in_name(bytes: &[u8]) -> Option<MediaName> {
    // A stand-in is small, so that no other picture is searched.
    const MOST_BYTES: usize = 512;
    const MOST_AFTER: usize = 4;
    if bytes.len() > MOST_BYTES {
        return None;
    }
    let at = bytes
        .windows(NAME.len())
        .position(|window| window == NAME.as_bytes())?;
    let rest = bytes.get(at..)?;
    let end = rest
        .iter()
        .position(|byte| !matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b':' | b'.' | b'-'))
        .unwrap_or(rest.len());
    let text = std::str::from_utf8(rest.get(..end)?).ok()?;
    // What follows the name may read as more of it: the checksum of the text of a PNG file, or
    // the end of the comment of an SVG file.
    (0..=MOST_AFTER).find_map(|cut| {
        let name = MediaName::parse(text.get(..text.len().checked_sub(cut)?)?)?;
        let whole = [
            png_stand_in(&name.to_string()),
            svg_stand_in(&name.to_string()),
        ];
        whole
            .iter()
            .any(|stand_in| stand_in == bytes)
            .then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::{Media, MediaName, names_in, png_stand_in, stand_in_name, svg_stand_in, with_ids};

    #[test]
    fn a_name_reads_as_it_is_written_and_nothing_else_does() {
        let name = MediaName::of(b"\xFF\xD8\xFF\xE0jpeg", "jpeg");
        assert_eq!((name.extension.as_str(), name.size), ("jpg", 8));
        assert_eq!(name.content_type(), "image/jpeg");
        let text = name.to_string();
        assert_eq!(MediaName::parse(&text), Some(name.clone()));
        for other in [
            text.replace("fo-media:", "media:"),
            text.to_uppercase(),
            format!("{text}.1"),
            text.replace(".jpg.", ".."),
            text.replace(".jpg.", ".j/g."),
            text.replace(".8", ".-8"),
            text.replace(".8", ""),
            text.replacen(name.sha256.get(..4).unwrap(), "", 1),
            "rId5".to_owned(),
        ] {
            assert_eq!(MediaName::parse(&other), None, "{other}");
        }
    }

    #[test]
    fn a_stand_in_says_the_picture_that_it_stands_for() {
        // Among many names some have a checksum that reads as more of the name.
        for seed in 0..2_000u32 {
            let name = MediaName::of(&seed.to_be_bytes(), "png");
            let text = name.to_string();
            assert_eq!(stand_in_name(&png_stand_in(&text)), Some(name.clone()));
            assert_eq!(stand_in_name(&svg_stand_in(&text)), Some(name));
        }
        let text = MediaName::of(b"x", "png").to_string();
        assert_eq!(stand_in_name(text.as_bytes()), None);
        assert_eq!(stand_in_name(b"\x89PNG"), None);
    }

    #[test]
    fn the_ids_of_pictures_give_way_in_either_quotes() {
        let markup = r#"<a:blip r:embed="rId5" r:link="rId6"/><x r:embed='rId7'/> :embed=rId5"#;
        let new = |id: &str| (id != "rId6").then(|| format!("{id}!"));
        assert_eq!(
            with_ids(markup, new),
            r#"<a:blip r:embed="rId5!" r:link="rId6"/><x r:embed='rId7!'/> :embed=rId5"#
        );
    }

    #[test]
    fn a_copy_waits_for_a_picture_until_its_bytes_come() {
        let (media, name) = (Media::default(), MediaName::of(b"bytes", "png"));
        let markup = format!(r#"<a:blip r:embed="{name}"/><a:blip r:embed="{name}"/>"#);
        assert_eq!(names_in(&markup), std::slice::from_ref(&name));
        let files = media.files_of(&markup);
        assert_eq!(files.len(), 1);
        assert_eq!(stand_in_name(&files[0].data), Some(name.clone()));
        assert_eq!(media.wanted(), [name]);
        let waited = [&b"other"[..], b"bytes"].map(|bytes| media.add(bytes));
        assert_eq!(waited, [false, true]);
        assert_eq!(
            (media.wanted(), media.take_fresh()),
            (Vec::new(), Vec::new())
        );
        assert_eq!(*media.files_of(&markup)[0].data, *b"bytes");
    }
}
