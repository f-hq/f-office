//! Embedded OpenType / ODTTF font extraction from `word/fontTable.xml` and its relationships.
//!
//! OOXML documents can embed fonts in `word/fonts/*.odttf` (obfuscated with a 16-byte GUID per
//! ECMA-376 Part 2, 14.2.1) or unobfuscated `.ttf`/`.otf` parts, referenced by `w:embedRegular`,
//! `w:embedBold`, `w:embedItalic`, and `w:embedBoldItalic` elements in `word/fontTable.xml`.
//!
//! Word binds each embedded face to the declaring `<w:font w:name="..."/>` family name (not the
//! embedded font file's internal `name` table) while selecting styles by each face's own OpenType
//! weight and italic flags, rejects faces with Restricted License Embedding (`OS/2` `fsType`),
//! and rejects faces whose `OS/2` `ulCodePageRange1` lacks the code-page bit for the `w:charset`
//! declared on that `<w:font>` entry.

use std::collections::HashMap;

use f_office_fonts::{FaceOrigin, FamilyName, FontDb, FontId};
use f_office_opc::Package;
use f_office_warnings::Name;

use crate::params::{
    MAX_EMBEDDED_FONT_PARTS, ODTTF_KEY_BYTES, ODTTF_XOR_BYTES, OS2_FS_TYPE_PERMISSION_MASK,
    OS2_FS_TYPE_RESTRICTED,
};
use crate::styles::EmbeddedFontRef;
use crate::warnings::{Reason, Warning, Warnings};
use crate::{Error, parts};

/// One embedded face bound to a `<w:font w:name="..."/>` entry together with whether that entry
/// declared an East Asian `w:charset` (`80`, `81`, `86`, or `88`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BoundEmbeddedFace {
    pub(crate) font: FontId,
    pub(crate) east_asian_charset: bool,
}

/// Mapping from `<w:font w:name="..."/>` family names to their bound embedded faces in an
/// effective [`FontDb`].
pub(crate) type EmbeddedBindings = HashMap<FamilyName, Vec<BoundEmbeddedFace>>;

/// Document-embedded fonts loaded from `word/fontTable.xml` together with their `<w:font w:name>`
/// bindings.
#[derive(Clone)]
pub(crate) struct EmbeddedFonts {
    db: FontDb,
    bindings: HashMap<FamilyName, Vec<(u32, bool)>>,
}

impl EmbeddedFonts {
    /// Returns a shallow clone of `base` with these embedded faces appended.
    pub(crate) fn merge_into(&self, base: &FontDb) -> FontDb {
        base.with_embedded(&self.db)
    }

    /// Resolves the `<w:font w:name="..."/>` bindings to [`BoundEmbeddedFace`]s inside `effective`,
    /// which must be the result of [`Self::merge_into`] (so the embedded faces occupy the final
    /// `self.db.len()` slots of `effective`).
    pub(crate) fn bindings_in(&self, effective: &FontDb) -> EmbeddedBindings {
        let Some(offset) = effective
            .len()
            .checked_sub(self.db.len())
            .and_then(|value| u32::try_from(value).ok())
        else {
            return HashMap::new();
        };
        let mut out = HashMap::with_capacity(self.bindings.len());
        for (family, locals) in &self.bindings {
            let shifted: Vec<BoundEmbeddedFace> = locals
                .iter()
                .filter_map(|&(local, east_asian_charset)| {
                    let font = FontId::from_index(offset.checked_add(local)?);
                    (effective.origin(font) == Some(FaceOrigin::Embedded)).then_some(
                        BoundEmbeddedFace {
                            font,
                            east_asian_charset,
                        },
                    )
                })
                .collect();
            if !shifted.is_empty() {
                out.insert(family.clone(), shifted);
            }
        }
        out
    }
}

/// Decoded embedded font part cached across multiple `<w:font>` entries that reference the same
/// `(target, font_key)` pair.
struct LoadedPart {
    faces: Vec<FontId>,
}

/// Extracts and decodes all valid embedded fonts referenced by `word/fontTable.xml` into an
/// [`EmbeddedFonts`] bundle tagged with [`FaceOrigin::Embedded`] and bound to each declaring
/// `<w:font w:name="..."/>`.
///
/// Returns `Ok(None)` when the package has no font table part, the document declares no
/// embedded fonts, or none of them decode and match their declared East Asian character set.
/// Missing, external, malformed, or unreadable embedded font parts emit [`Warning::PartSkipped`]
/// without aborting document open.
pub(crate) fn load(
    package: &Package,
    (font_table_part, refs): (Option<String>, &[EmbeddedFontRef]),
    warnings: &mut Warnings,
) -> Result<Option<EmbeddedFonts>, Error> {
    let Some(font_table_part) = font_table_part.filter(|_| !refs.is_empty()) else {
        return Ok(None);
    };
    let font_table_part = font_table_part.as_str();
    let relationships = parts::relationships(package, font_table_part, warnings)?;
    let mut db = FontDb::new();
    let mut bindings: HashMap<FamilyName, Vec<(u32, bool)>> = HashMap::new();
    let mut loaded_parts: HashMap<(String, Option<String>), Option<LoadedPart>> = HashMap::new();
    let mut decoded_count = 0usize;

    for entry in refs {
        let Some(rel) = relationships.iter().find(|rel| rel.id == entry.rel_id) else {
            warnings.push(Warning::PartSkipped {
                part: Name::new(font_table_part),
                reason: Reason::Unlinked,
            });
            continue;
        };
        if rel.external {
            warnings.push(Warning::PartSkipped {
                part: Name::new(&rel.target),
                reason: Reason::Unlinked,
            });
            continue;
        }
        let cache_key = (rel.target.clone(), entry.font_key.clone());
        let part = if let Some(cached) = loaded_parts.get(&cache_key) {
            cached.as_ref()
        } else {
            if decoded_count >= MAX_EMBEDDED_FONT_PARTS {
                break;
            }
            let loaded = decode_part(
                package,
                &rel.target,
                entry.font_key.as_deref(),
                &mut db,
                warnings,
            );
            if loaded.is_some() {
                decoded_count += 1;
            }
            loaded_parts.entry(cache_key).or_insert(loaded).as_ref()
        };
        let Some(part) = part else {
            continue;
        };
        let matching: Vec<u32> = part
            .faces
            .iter()
            .filter_map(|&id| {
                accepts_embedded_face(&db, id, entry.charset_code_page_bit).then_some(id.index())
            })
            .collect();
        if !matching.is_empty() {
            let slot = bindings.entry(entry.family.clone()).or_default();
            for local_id in matching {
                if let Some((_, east_asian)) = slot.iter_mut().find(|(id, _)| *id == local_id) {
                    *east_asian |= entry.east_asian_charset;
                } else {
                    slot.push((local_id, entry.east_asian_charset));
                }
            }
        }
    }

    Ok((!bindings.is_empty()).then_some(EmbeddedFonts { db, bindings }))
}

fn decode_part(
    package: &Package,
    target: &str,
    font_key: Option<&str>,
    db: &mut FontDb,
    warnings: &mut Warnings,
) -> Option<LoadedPart> {
    let bytes = match package.read_part(target) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            warnings.push(Warning::PartSkipped {
                part: Name::new(target),
                reason: Reason::Missing,
            });
            return None;
        }
        Err(_) => {
            warnings.push(Warning::PartSkipped {
                part: Name::new(target),
                reason: Reason::Unsupported,
            });
            return None;
        }
    };
    let decoded = if let Some(key_str) = font_key {
        let Some(key) = parse_font_key(key_str) else {
            warnings.push(Warning::PartSkipped {
                part: Name::new(target),
                reason: Reason::Unsupported,
            });
            return None;
        };
        let mut decoded = bytes;
        deobfuscate_odttf(&mut decoded, &key);
        decoded
    } else {
        bytes
    };
    let Ok(faces) = db.add_embedded_font(decoded) else {
        warnings.push(Warning::PartSkipped {
            part: Name::new(target),
            reason: Reason::Unsupported,
        });
        return None;
    };
    Some(LoadedPart { faces })
}

/// Whether Windows GDI accepts an embedded face `id` in `db` for a `<w:font>` entry requiring
/// `required_code_page_bit`: Restricted License Embedding (`fsType & 0x000F == 0x0002`) is always
/// rejected, and any declared specific `w:charset` requires its `OS/2` `ulCodePageRange1` bit when
/// `OS/2` version 1+ is present.
fn accepts_embedded_face(db: &FontDb, id: FontId, required_code_page_bit: Option<u32>) -> bool {
    if db
        .fs_type(id)
        .is_some_and(|fs_type| (fs_type & OS2_FS_TYPE_PERMISSION_MASK) == OS2_FS_TYPE_RESTRICTED)
    {
        return false;
    }
    let (Some(bits), Some(bit)) = (db.code_page_ranges(id), required_code_page_bit) else {
        return true;
    };
    bit < u64::BITS && (bits & (1_u64 << bit)) != 0
}

/// Parses an OOXML `w:fontKey` GUID (such as `{1A889E35-5035-426C-8991-AC4C48147CC6}`) into its
/// 16-byte XOR key in reversed byte order per ECMA-376 Part 2, 14.2.1.
pub(crate) fn parse_font_key(guid: &str) -> Option<[u8; ODTTF_KEY_BYTES]> {
    let trimmed = guid.trim();
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(trimmed);
    let mut hex_bytes = [0u8; ODTTF_KEY_BYTES * 2];
    let mut count = 0usize;
    for byte in inner.bytes() {
        if byte == b'-' {
            continue;
        }
        if !byte.is_ascii_hexdigit() {
            return None;
        }
        let slot = hex_bytes.get_mut(count)?;
        *slot = byte;
        count += 1;
    }
    if count != hex_bytes.len() {
        return None;
    }
    let mut key = [0u8; ODTTF_KEY_BYTES];
    // ECMA-376 Part 2 §14.2.1 reverses the 16 GUID bytes before XORing.
    for (slot, pair) in key
        .iter_mut()
        .zip(hex_bytes.as_chunks::<2>().0.iter().rev())
    {
        let pair_str = std::str::from_utf8(pair).ok()?;
        *slot = u8::try_from(crate::numbers::hex(pair_str)?).ok()?;
    }
    Some(key)
}

/// XORs the first 32 bytes (or fewer for shorter buffers) of an ODTTF stream in place with the
/// reversed 16-byte GUID key repeated twice (ECMA-376 Part 2, 14.2.1).
pub(crate) fn deobfuscate_odttf(bytes: &mut [u8], key: &[u8; ODTTF_KEY_BYTES]) {
    for (byte, &mask) in bytes
        .iter_mut()
        .take(ODTTF_XOR_BYTES)
        .zip(key.iter().cycle())
    {
        *byte ^= mask;
    }
}

#[cfg(test)]
mod tests {
    use super::{deobfuscate_odttf, load, parse_font_key};
    use crate::params::{GB2312_CODE_PAGE_BIT, LATIN_CODE_PAGE_BIT, OS2_FS_TYPE_RESTRICTED};
    use crate::styles::EmbeddedFontRef;
    use crate::warnings::{Reason, Warning, Warnings};
    use f_office_fonts::{FaceOrigin, FamilyName, FontDb};
    use f_office_opc::testing::Builder;
    use f_office_opc::{Limits, Package};

    const CARLITO: &[u8] = include_bytes!(concat!(
        env!(
            "F_OFFICE_UNIT_TEST_FONTS",
            "set F_OFFICE_UNIT_TEST_FONTS to the folder of the test fonts, which holds Carlito-Regular.ttf"
        ),
        "/Carlito-Regular.ttf"
    ));

    #[test]
    fn parses_font_key_and_reverses_guid_bytes() {
        let key = parse_font_key("{1A889E35-5035-426C-8991-AC4C48147CC6}").unwrap();
        assert_eq!(
            key,
            [
                0xC6, 0x7C, 0x14, 0x48, 0x4C, 0xAC, 0x91, 0x89, 0x6C, 0x42, 0x35, 0x50, 0x35, 0x9E,
                0x88, 0x1A,
            ]
        );
        // Unbraced lowercase works identically.
        assert_eq!(
            parse_font_key("1a889e35-5035-426c-8991-ac4c48147cc6"),
            Some(key)
        );
        assert_eq!(parse_font_key("not-a-guid"), None);
        assert_eq!(
            parse_font_key("{1A889E35-5035-426C-8991-AC4C48147CC}"),
            None
        );
    }

    #[test]
    fn deobfuscates_only_first_32_bytes_reversibly() {
        let key = parse_font_key("{1A889E35-5035-426C-8991-AC4C48147CC6}").unwrap();
        let mut obfuscated = CARLITO.to_vec();
        deobfuscate_odttf(&mut obfuscated, &key);
        assert_ne!(&obfuscated[..32], &CARLITO[..32]);
        assert_eq!(&obfuscated[32..], &CARLITO[32..]);

        deobfuscate_odttf(&mut obfuscated, &key);
        assert_eq!(obfuscated.as_slice(), CARLITO);
    }

    fn with_fs_type(bytes: &[u8], fs_type: u16) -> Vec<u8> {
        let mut patched = bytes.to_vec();
        let num_tables = usize::from(u16::from_be_bytes([patched[4], patched[5]]));
        for idx in 0..num_tables {
            let rec = 12 + idx * 16;
            if &patched[rec..rec + 4] == b"OS/2" {
                let offset =
                    u32::from_be_bytes(patched[rec + 8..rec + 12].try_into().unwrap()) as usize;
                patched[offset + 8..offset + 10].copy_from_slice(&fs_type.to_be_bytes());
                break;
            }
        }
        patched
    }

    #[test]
    fn loads_obfuscated_odttf_binds_declared_family_and_checks_charset() {
        let guid = "{1A889E35-5035-426C-8991-AC4C48147CC6}";
        let key = parse_font_key(guid).unwrap();
        let mut obfuscated = CARLITO.to_vec();
        deobfuscate_odttf(&mut obfuscated, &key);

        let zip = Builder::default()
            .relationship("", "rMain", "officeDocument", "word/document.xml")
            .part("word/document.xml", b"<w:document/>")
            .relationship("word/fontTable.xml", "rOk", "font", "fonts/font1.odttf")
            .part("word/fonts/font1.odttf", obfuscated)
            .relationship("word/fontTable.xml", "rMiss", "font", "fonts/missing.odttf")
            .relationship("word/fontTable.xml", "rBad", "font", "fonts/bad.odttf")
            .part("word/fonts/bad.odttf", b"not a font")
            .zip()
            .unwrap();
        let package = Package::open(&zip, &Limits::default()).unwrap();

        let refs = vec![
            EmbeddedFontRef {
                family: FamilyName::from_static("DeclaredAlias"),
                charset_code_page_bit: Some(LATIN_CODE_PAGE_BIT),
                east_asian_charset: false,
                rel_id: "rOk".to_owned(),
                font_key: Some(guid.to_owned()),
            },
            EmbeddedFontRef {
                family: FamilyName::from_static("RejectedChineseAlias"),
                charset_code_page_bit: Some(GB2312_CODE_PAGE_BIT),
                east_asian_charset: true,
                rel_id: "rOk".to_owned(),
                font_key: Some(guid.to_owned()),
            },
            EmbeddedFontRef {
                family: FamilyName::from_static("MissingFont"),
                charset_code_page_bit: None,
                east_asian_charset: false,
                rel_id: "rMiss".to_owned(),
                font_key: Some(guid.to_owned()),
            },
            EmbeddedFontRef {
                family: FamilyName::from_static("BadFont"),
                charset_code_page_bit: None,
                east_asian_charset: false,
                rel_id: "rBad".to_owned(),
                font_key: Some("invalid-guid".to_owned()),
            },
        ];
        let mut warnings = Warnings::new();
        let embedded = load(
            &package,
            (Some("word/fontTable.xml".to_owned()), &refs),
            &mut warnings,
        )
        .unwrap()
        .expect("valid odttf should load");
        let base = FontDb::new();
        let effective = embedded.merge_into(&base);
        let bindings = embedded.bindings_in(&effective);
        let bound_ids = bindings
            .get(&FamilyName::from_static("declaredalias"))
            .expect("DeclaredAlias should bind case-insensitively");
        assert_eq!(bound_ids.len(), 1);
        assert!(!bound_ids[0].east_asian_charset);
        assert_eq!(
            effective.origin(bound_ids[0].font),
            Some(FaceOrigin::Embedded)
        );
        assert!(!bindings.contains_key(&FamilyName::from_static("RejectedChineseAlias")));
        assert!(!bindings.contains_key(&FamilyName::from_static("Carlito")));

        let skipped: Vec<_> = warnings
            .into_iter()
            .filter_map(|(w, _)| match w {
                Warning::PartSkipped { part, reason } => Some((part.to_string(), reason)),
                _ => None,
            })
            .collect();
        assert!(skipped.contains(&("word/fonts/missing.odttf".to_owned(), Reason::Missing)));
        assert!(skipped.contains(&("word/fonts/bad.odttf".to_owned(), Reason::Unsupported)));
    }

    #[test]
    fn rejects_restricted_license_embedding_fs_type() {
        let restricted = with_fs_type(CARLITO, OS2_FS_TYPE_RESTRICTED);
        let zip = Builder::default()
            .relationship("", "rMain", "officeDocument", "word/document.xml")
            .part("word/document.xml", b"<w:document/>")
            .relationship(
                "word/fontTable.xml",
                "rRestricted",
                "font",
                "fonts/restricted.ttf",
            )
            .part("word/fonts/restricted.ttf", restricted)
            .zip()
            .unwrap();
        let package = Package::open(&zip, &Limits::default()).unwrap();
        let refs = vec![EmbeddedFontRef {
            family: FamilyName::from_static("RestrictedAlias"),
            charset_code_page_bit: Some(LATIN_CODE_PAGE_BIT),
            east_asian_charset: false,
            rel_id: "rRestricted".to_owned(),
            font_key: None,
        }];
        let mut warnings = Warnings::new();
        let embedded = load(
            &package,
            (Some("word/fontTable.xml".to_owned()), &refs),
            &mut warnings,
        )
        .unwrap();
        assert!(
            embedded.is_none(),
            "Restricted License Embedding (fsType=0x0002) must be rejected"
        );
    }

    /// Encodes a single-face SFNT font into a minimal WOFF2 container (untransformed tables,
    /// uncompressed RFC 7932 Brotli metablocks).
    fn wrap_woff2(sfnt: &[u8]) -> Vec<u8> {
        let count = u16::from_be_bytes([sfnt[4], sfnt[5]]);
        let (mut dir, mut raw) = (Vec::new(), Vec::new());
        let mut sfnt_len = 12_u32 + 16_u32 * u32::from(count);
        for idx in 0..usize::from(count) {
            let rec = 12 + idx * 16;
            let tag = &sfnt[rec..rec + 4];
            let off = u32::from_be_bytes(sfnt[rec + 8..rec + 12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(sfnt[rec + 12..rec + 16].try_into().unwrap());
            dir.push(if matches!(tag, b"glyf" | b"loca") {
                0xFF
            } else {
                0x3F
            });
            dir.extend_from_slice(tag);
            push_woff2_u128_len(&mut dir, len);
            raw.extend_from_slice(&sfnt[off..off + len as usize]);
            sfnt_len += (len + 3) & !3;
        }
        let brotli = encode_uncompressed_brotli(&raw);
        let total = (48 + dir.len() + brotli.len() + 3) & !3;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"wOF2");
        out.extend_from_slice(&sfnt[..4]);
        out.extend_from_slice(&u32::try_from(total).unwrap().to_be_bytes());
        out.extend_from_slice(&count.to_be_bytes());
        out.extend_from_slice(&0_u16.to_be_bytes());
        out.extend_from_slice(&sfnt_len.to_be_bytes());
        out.extend_from_slice(&u32::try_from(brotli.len()).unwrap().to_be_bytes());
        out.extend_from_slice(&[0_u8; 24]);
        out.extend_from_slice(&dir);
        out.extend_from_slice(&brotli);
        out.resize(total, 0);
        out
    }

    fn push_woff2_u128_len(out: &mut Vec<u8>, mut value: u32) {
        let mut digits = [0_u8; 5];
        let mut n = 0;
        loop {
            digits[n] = (value & 0x7F) as u8;
            value >>= 7;
            n += 1;
            if value == 0 {
                break;
            }
        }
        for i in (0..n).rev() {
            out.push(digits[i] | if i > 0 { 0x80 } else { 0 });
        }
    }

    fn encode_uncompressed_brotli(data: &[u8]) -> Vec<u8> {
        let mut state = (Vec::new(), 0_u64, 0_u32);
        let push = |(bytes, acc, bits): &mut (Vec<u8>, u64, u32), val: u64, count: u32| {
            *acc |= (val & ((1_u64 << count) - 1)) << *bits;
            *bits += count;
            while *bits >= 8 {
                bytes.push((*acc & 0xFF) as u8);
                *acc >>= 8;
                *bits -= 8;
            }
        };
        push(&mut state, 0, 1);
        for chunk in data.chunks(65_536) {
            push(&mut state, 0, 1);
            push(&mut state, 0, 2);
            push(&mut state, u64::try_from(chunk.len() - 1).unwrap(), 16);
            push(&mut state, 1, 1);
            if state.2 > 0 {
                state.0.push((state.1 & 0xFF) as u8);
                state.1 = 0;
                state.2 = 0;
            }
            state.0.extend_from_slice(chunk);
        }
        push(&mut state, 1, 1);
        push(&mut state, 1, 1);
        if state.2 > 0 {
            state.0.push((state.1 & 0xFF) as u8);
        }
        state.0
    }

    #[test]
    fn enforces_fs_type_and_code_page_checks_on_woff2_embedded_fonts() {
        let ok_woff2 = wrap_woff2(CARLITO);
        let restricted_woff2 = wrap_woff2(&with_fs_type(CARLITO, OS2_FS_TYPE_RESTRICTED));
        let zip = Builder::default()
            .relationship("", "rMain", "officeDocument", "word/document.xml")
            .part("word/document.xml", b"<w:document/>")
            .relationship("word/fontTable.xml", "rOk", "font", "fonts/ok.woff2")
            .part("word/fonts/ok.woff2", ok_woff2)
            .relationship(
                "word/fontTable.xml",
                "rRes",
                "font",
                "fonts/restricted.woff2",
            )
            .part("word/fonts/restricted.woff2", restricted_woff2)
            .zip()
            .unwrap();
        let package = Package::open(&zip, &Limits::default()).unwrap();
        let refs = vec![
            EmbeddedFontRef {
                family: FamilyName::from_static("Woff2Latin"),
                charset_code_page_bit: Some(LATIN_CODE_PAGE_BIT),
                east_asian_charset: false,
                rel_id: "rOk".to_owned(),
                font_key: None,
            },
            EmbeddedFontRef {
                family: FamilyName::from_static("Woff2WrongCharset"),
                charset_code_page_bit: Some(GB2312_CODE_PAGE_BIT),
                east_asian_charset: true,
                rel_id: "rOk".to_owned(),
                font_key: None,
            },
            EmbeddedFontRef {
                family: FamilyName::from_static("Woff2Restricted"),
                charset_code_page_bit: Some(LATIN_CODE_PAGE_BIT),
                east_asian_charset: false,
                rel_id: "rRes".to_owned(),
                font_key: None,
            },
        ];
        let mut warnings = Warnings::new();
        let embedded = load(
            &package,
            (Some("word/fontTable.xml".to_owned()), &refs),
            &mut warnings,
        )
        .unwrap()
        .expect("unrestricted Latin WOFF2 font should load");
        let effective = embedded.merge_into(&FontDb::new());
        let bindings = embedded.bindings_in(&effective);
        assert!(bindings.contains_key(&FamilyName::from_static("woff2latin")));
        assert!(!bindings.contains_key(&FamilyName::from_static("woff2wrongcharset")));
        assert!(!bindings.contains_key(&FamilyName::from_static("woff2restricted")));
    }
}
