//! Hyphenation points of words.
//!
//! A point is a place inside a word where a line may end with a hyphen, given as the number of
//! letters before it. [`HyphenationPatterns::points`] gives the points of a word in a
//! [`Language`]: from the language's list of words with their points when the word is in it,
//! and else from the language's hyphenation patterns (Liang's method). A list holds the points
//! that leave at least [`LISTED_BEFORE`] letters before them and [`LISTED_AFTER`] after them; the
//! patterns give a listed word's points nearer its edges. The fewest letters that a point leaves
//! before and after it are the caller's rule.
//!
//! The caller owns the patterns that it hyphenates with, as it owns its fonts: a
//! [`HyphenationPatterns`] value holds the languages embedded in the build and those that the
//! caller loads into it, and nothing that one caller loads changes what another gets.
//!
//! The patterns are files of the hyph-utf8 project under permissive licences (MIT, LPPL, BSD, or
//! FSF All-Permissive), each with its copyright and licence notice in the crate's folder `data`.
//! English, French, and Spanish are always embedded; German and the remaining
//! languages are embedded when the default `extended-languages` feature is enabled and can
//! otherwise be loaded with [`HyphenationPatterns::load`]. The word lists (`words-en.txt`,
//! `words-fr.txt`, `words-es.txt`) hold the points that Word for Windows gives words of general
//! word lists, for the words where they differ from those of the patterns: one word a line, with
//! a hyphen at each point.

mod liang;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::io::Read as _;
use std::sync::{Arc, OnceLock};

use flate2::read::ZlibDecoder;
use liang::{Patterns, split_marked};

/// The fewest letters before a point that the lists cover: the points of a listed word that
/// leave fewer letters before them come from the patterns.
pub const LISTED_BEFORE: usize = 2;

/// The fewest letters after a point that the lists cover: the points of a listed word that
/// leave fewer letters after them come from the patterns.
pub const LISTED_AFTER: usize = 3;

/// Maximum byte size accepted by [`HyphenationPatterns::load`] for a single hyph-utf8 `.tex`
/// pattern blob (1 MiB).
pub const MAX_PATTERN_BYTES: usize = 1_048_576;

/// All languages recognized by [`Language`].
pub const ALL_LANGUAGES: &[Language] = &[
    Language::English,
    Language::French,
    Language::Spanish,
    Language::German,
    Language::GermanSwiss,
    Language::Italian,
    Language::Portuguese,
    Language::Dutch,
    Language::Russian,
    Language::Polish,
    Language::Turkish,
    Language::Swedish,
    Language::NorwegianBokmal,
    Language::NorwegianNynorsk,
    Language::Danish,
    Language::Greek,
    Language::Ukrainian,
];

/// Why [`HyphenationPatterns::load`] rejected a pattern blob.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadError {
    /// The input exceeded [`MAX_PATTERN_BYTES`].
    TooLarge {
        /// Byte length of the supplied text.
        bytes: usize,
        /// Maximum allowed byte length.
        limit: usize,
    },
    /// The input contained no `\patterns{...}` entries.
    Empty,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { bytes, limit } => {
                write!(
                    f,
                    "hyphenation pattern blob is {bytes} bytes (limit {limit})"
                )
            }
            Self::Empty => f.write_str("hyphenation pattern blob contains no patterns"),
        }
    }
}

impl std::error::Error for LoadError {}

/// A language with hyphenation patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Language {
    /// English, of every region.
    English,
    /// French, of every region.
    French,
    /// Spanish, of every region.
    Spanish,
    /// German (reformed orthography, `de`, `de-DE`, `de-AT`).
    German,
    /// Swiss German (`de-CH`, `de-LI`).
    GermanSwiss,
    /// Italian (`it`).
    Italian,
    /// Portuguese (`pt`).
    Portuguese,
    /// Dutch (`nl`).
    Dutch,
    /// Russian (`ru`).
    Russian,
    /// Polish (`pl`).
    Polish,
    /// Turkish (`tr`).
    Turkish,
    /// Swedish (`sv`).
    Swedish,
    /// Norwegian Bokmål (`nb`, `no`).
    NorwegianBokmal,
    /// Norwegian Nynorsk (`nn`).
    NorwegianNynorsk,
    /// Danish (`da`).
    Danish,
    /// Modern Greek, monotonic spelling (`el`).
    Greek,
    /// Ukrainian (`uk`).
    Ukrainian,
}

/// The file `$name` of `data/`, compressed with zlib by the build script; [`inflated`] gives its
/// text.
macro_rules! embedded {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".zz"))
    };
}

/// Embedded static pattern sources for a built-in language, each a file of [`embedded!`], or no
/// bytes for a language without it.
struct EmbeddedSources {
    patterns: &'static [u8],
    extra_exceptions: &'static [u8],
    word_list: &'static [u8],
}

/// The text of `file`, a file of [`embedded!`]; the empty text for no bytes. The build script made
/// the file from UTF-8 text, so its text always reads.
fn inflated(file: &[u8]) -> String {
    let mut text = String::new();
    if ZlibDecoder::new(file).read_to_string(&mut text).is_err() {
        text.clear();
    }
    text
}

impl Language {
    /// The language of a BCP-47 language tag such as `en-US` or `de-CH`, in any case;
    /// `None` for a language without patterns.
    #[must_use]
    pub fn of_tag(tag: &str) -> Option<Self> {
        let mut parts = tag.split(['-', '_']);
        let primary = parts.next().unwrap_or_default().to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Self::English),
            "fr" => Some(Self::French),
            "es" => Some(Self::Spanish),
            "de" => {
                let swiss = parts
                    .any(|sub| sub.eq_ignore_ascii_case("ch") || sub.eq_ignore_ascii_case("li"));
                Some(if swiss {
                    Self::GermanSwiss
                } else {
                    Self::German
                })
            }
            "it" => Some(Self::Italian),
            "pt" => Some(Self::Portuguese),
            "nl" => Some(Self::Dutch),
            "ru" => Some(Self::Russian),
            "pl" => Some(Self::Polish),
            "tr" => Some(Self::Turkish),
            "sv" => Some(Self::Swedish),
            "nb" | "no" => Some(Self::NorwegianBokmal),
            "nn" => Some(Self::NorwegianNynorsk),
            "da" => Some(Self::Danish),
            "el" => Some(Self::Greek),
            "uk" => Some(Self::Ukrainian),
            _ => None,
        }
    }

    /// Canonical BCP-47 tag for this language (such as `"en"` or `"de-CH"`).
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::French => "fr",
            Self::Spanish => "es",
            Self::German => "de",
            Self::GermanSwiss => "de-CH",
            Self::Italian => "it",
            Self::Portuguese => "pt",
            Self::Dutch => "nl",
            Self::Russian => "ru",
            Self::Polish => "pl",
            Self::Turkish => "tr",
            Self::Swedish => "sv",
            Self::NorwegianBokmal => "nb",
            Self::NorwegianNynorsk => "nn",
            Self::Danish => "da",
            Self::Greek => "el",
            Self::Ukrainian => "uk",
        }
    }

    /// Embedded sources for core languages (always compiled in).
    const fn core_sources(self) -> Option<EmbeddedSources> {
        match self {
            Self::English => Some(EmbeddedSources {
                patterns: embedded!("hyph-en-gb.tex"),
                extra_exceptions: &[],
                word_list: embedded!("words-en.txt"),
            }),
            Self::French => Some(EmbeddedSources {
                patterns: embedded!("hyph-fr.tex"),
                extra_exceptions: &[],
                word_list: embedded!("words-fr.txt"),
            }),
            Self::Spanish => Some(EmbeddedSources {
                patterns: embedded!("hyph-es.tex"),
                extra_exceptions: &[],
                word_list: embedded!("words-es.txt"),
            }),
            _ => None,
        }
    }

    /// Embedded sources for extended languages (compiled in with `extended-languages`).
    #[cfg(feature = "extended-languages")]
    const fn extended_sources(self) -> Option<EmbeddedSources> {
        const fn plain(patterns: &'static [u8]) -> EmbeddedSources {
            EmbeddedSources {
                patterns,
                extra_exceptions: &[],
                word_list: &[],
            }
        }
        match self {
            Self::German => Some(plain(embedded!("hyph-de-1996.tex"))),
            Self::GermanSwiss => Some(plain(embedded!("hyph-de-ch-1901.tex"))),
            Self::Italian => Some(plain(embedded!("hyph-it.tex"))),
            Self::Portuguese => Some(plain(embedded!("hyph-pt.tex"))),
            Self::Dutch => Some(plain(embedded!("hyph-nl.tex"))),
            Self::Russian => Some(plain(embedded!("hyph-ru.tex"))),
            Self::Polish => Some(plain(embedded!("hyph-pl.tex"))),
            Self::Turkish => Some(plain(embedded!("hyph-tr.tex"))),
            Self::Swedish => Some(plain(embedded!("hyph-sv.tex"))),
            Self::NorwegianBokmal => Some(EmbeddedSources {
                patterns: embedded!("hyph-no.tex"),
                extra_exceptions: embedded!("hyph-nb.tex"),
                word_list: &[],
            }),
            Self::NorwegianNynorsk => Some(EmbeddedSources {
                patterns: embedded!("hyph-no.tex"),
                extra_exceptions: embedded!("hyph-nn.tex"),
                word_list: &[],
            }),
            Self::Danish => Some(plain(embedded!("hyph-da.tex"))),
            Self::Greek => Some(plain(embedded!("hyph-el-monoton.tex"))),
            Self::Ukrainian => Some(plain(embedded!("hyph-uk.tex"))),
            _ => None,
        }
    }

    #[cfg(not(feature = "extended-languages"))]
    const fn extended_sources(self) -> Option<EmbeddedSources> {
        let _ = self;
        None
    }

    const fn embedded_sources(self) -> Option<EmbeddedSources> {
        if let Some(core) = self.core_sources() {
            Some(core)
        } else {
            self.extended_sources()
        }
    }

    /// The patterns and the list of the language as the build embeds them, read once in a
    /// process: a cache of constant data, so a call gives the same tables whenever it comes.
    fn embedded_tables(self) -> Option<&'static Tables> {
        static EMBEDDED: [OnceLock<Tables>; ALL_LANGUAGES.len()] =
            [const { OnceLock::new() }; ALL_LANGUAGES.len()];
        let sources = self.embedded_sources()?;
        let index = ALL_LANGUAGES
            .iter()
            .position(|language| *language == self)?;
        let cell = EMBEDDED.get(index)?;
        Some(cell.get_or_init(|| Tables {
            patterns: Patterns::read_with_exceptions(
                &inflated(sources.patterns),
                &inflated(sources.extra_exceptions),
            ),
            listed: read_list(&inflated(sources.word_list)),
        }))
    }
}

/// The hyphenation patterns that a caller hyphenates with: the languages of the build that it
/// takes ([`Self::embedded`]) and those that it loads ([`Self::load`]). The caller owns them, as
/// it owns its fonts, and passes them to each layout; a clone shares the loaded tables. Two
/// values are equal when they hold the same embedded languages and the same loaded tables.
#[derive(Clone)]
pub struct HyphenationPatterns {
    /// The languages whose embedded tables the value holds.
    embedded: BTreeSet<Language>,
    /// The tables that the caller loaded, of languages that are not in `embedded`.
    loaded: BTreeMap<Language, Arc<Tables>>,
}

impl HyphenationPatterns {
    /// The patterns of every language that the build embeds: English, French and Spanish, and
    /// the other languages of [`ALL_LANGUAGES`] with the feature `extended-languages`.
    #[must_use]
    pub fn embedded() -> Self {
        Self {
            embedded: ALL_LANGUAGES
                .iter()
                .copied()
                .filter(|language| language.embedded_sources().is_some())
                .collect(),
            loaded: BTreeMap::new(),
        }
    }

    /// The patterns of no language, into which a caller loads only the languages that it wants.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            embedded: BTreeSet::new(),
            loaded: BTreeMap::new(),
        }
    }

    /// Whether the value holds the patterns of `language`.
    #[must_use]
    pub fn has(&self, language: Language) -> bool {
        self.embedded.contains(&language) || self.loaded.contains_key(&language)
    }

    /// Loads a `hyph-utf8` `.tex` pattern file for `language` into this value, such as for a
    /// language that a lean build (without `extended-languages`) does not embed.
    ///
    /// Returns `Ok(true)` if the patterns were newly loaded, or `Ok(false)` if the value already
    /// holds patterns of `language`.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::TooLarge`] if `patterns_tex` exceeds [`MAX_PATTERN_BYTES`], or
    /// [`LoadError::Empty`] if no `\patterns{...}` entries were parsed.
    pub fn load(&mut self, language: Language, patterns_tex: &str) -> Result<bool, LoadError> {
        if patterns_tex.len() > MAX_PATTERN_BYTES {
            return Err(LoadError::TooLarge {
                bytes: patterns_tex.len(),
                limit: MAX_PATTERN_BYTES,
            });
        }
        if self.has(language) {
            return Ok(false);
        }
        let patterns = Patterns::read(patterns_tex);
        if patterns.is_empty() {
            return Err(LoadError::Empty);
        }
        let tables = Tables {
            patterns,
            listed: HashMap::new(),
        };
        self.loaded.insert(language, Arc::new(tables));
        Ok(true)
    }

    /// The tables of `language`, or `None` when the value holds no patterns of it.
    fn tables(&self, language: Language) -> Option<&Tables> {
        if self.embedded.contains(&language) {
            return language.embedded_tables();
        }
        self.loaded.get(&language).map(Arc::as_ref)
    }

    /// The points of `word`, a word of letters, in `language`, as the numbers of letters before
    /// them, in increasing order, from 1 letter before to 1 letter after: the caller keeps those
    /// that leave enough letters on each side. The word counts in lower case; a word whose lower
    /// case has another number of letters has no points, and so has every word of a language
    /// whose patterns the value does not hold.
    #[must_use]
    pub fn points(&self, language: Language, word: &str) -> Vec<usize> {
        let Some(lower) = lowercase_word(language, word) else {
            return Vec::new();
        };
        let Some(tables) = self.tables(language) else {
            return Vec::new();
        };
        tables.points(&lower)
    }

    /// The points that the patterns of `language` alone give `word`, a word of letters, in the
    /// range that the lists cover: those that leave at least [`LISTED_BEFORE`] letters before
    /// them and [`LISTED_AFTER`] after them.
    #[must_use]
    pub fn pattern_points(&self, language: Language, word: &str) -> Vec<usize> {
        let Some(lower) = lowercase_word(language, word) else {
            return Vec::new();
        };
        let Some(tables) = self.tables(language) else {
            return Vec::new();
        };
        let letters = lower.chars().count();
        let mut points = tables.patterns.points(&lower);
        points.retain(|point| listed_range(*point, letters));
        points
    }
}

impl Default for HyphenationPatterns {
    /// The patterns that the build embeds ([`Self::embedded`]).
    fn default() -> Self {
        Self::embedded()
    }
}

impl PartialEq for HyphenationPatterns {
    fn eq(&self, other: &Self) -> bool {
        self.embedded == other.embedded
            && self.loaded.len() == other.loaded.len()
            && self.loaded.iter().zip(&other.loaded).all(
                |((language, tables), (other_language, other_tables))| {
                    language == other_language && Arc::ptr_eq(tables, other_tables)
                },
            )
    }
}

impl Eq for HyphenationPatterns {}

impl fmt::Debug for HyphenationPatterns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HyphenationPatterns")
            .field("embedded", &self.embedded)
            .field("loaded", &self.loaded.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// The patterns and the list of one language.
struct Tables {
    patterns: Patterns,
    listed: HashMap<Box<str>, Box<[usize]>>,
}

impl Tables {
    /// The points of `word`, a word of lowercase letters, as [`HyphenationPatterns::points`]
    /// gives them.
    fn points(&self, word: &str) -> Vec<usize> {
        let patterns = self.patterns.points(word);
        let Some(listed) = self.listed.get(word) else {
            return patterns;
        };
        let letters = word.chars().count();
        let mut points = listed.to_vec();
        points.extend(
            patterns
                .into_iter()
                .filter(|point| !listed_range(*point, letters)),
        );
        points.sort_unstable();
        points
    }
}

/// Whether a point after `point` of a word's `letters` letters lies in the range that the lists
/// cover.
const fn listed_range(point: usize, letters: usize) -> bool {
    point >= LISTED_BEFORE && point + LISTED_AFTER <= letters
}

/// The words of a list with their points: one word a line, with a hyphen at each point; a line
/// that starts with `#` is a comment.
fn read_list(text: &str) -> HashMap<Box<str>, Box<[usize]>> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (word, points) = split_marked(line, '-');
            (word.into(), points.into())
        })
        .collect()
}

/// Lowercases `word` for `language`, preserving Turkish dotted/dotless `I`/`İ` mapping, and
/// returning `None` if lowercasing changes the number of Unicode scalar values.
fn lowercase_word(language: Language, word: &str) -> Option<String> {
    let lower = if language == Language::Turkish {
        let mut out = String::with_capacity(word.len());
        for ch in word.chars() {
            match ch {
                'I' => out.push('ı'),
                '\u{0130}' => out.push('i'),
                other => out.extend(other.to_lowercase()),
            }
        }
        out
    } else {
        word.to_lowercase()
    };
    (lower.chars().count() == word.chars().count()).then_some(lower)
}

#[cfg(test)]
mod tests {
    use super::{
        ALL_LANGUAGES, HyphenationPatterns, Language, LoadError, MAX_PATTERN_BYTES, Patterns,
        Tables, inflated, read_list,
    };

    /// Each embedded file reads as the text of `data/` that the build script compressed.
    #[test]
    fn embedded_files_read_as_their_text() -> std::io::Result<()> {
        let files: [(&str, &[u8]); 6] = [
            ("hyph-en-gb.tex", embedded!("hyph-en-gb.tex")),
            ("hyph-fr.tex", embedded!("hyph-fr.tex")),
            ("hyph-es.tex", embedded!("hyph-es.tex")),
            ("words-en.txt", embedded!("words-en.txt")),
            ("words-fr.txt", embedded!("words-fr.txt")),
            ("words-es.txt", embedded!("words-es.txt")),
        ];
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        for (name, file) in files {
            assert_eq!(
                inflated(file),
                std::fs::read_to_string(data.join(name))?,
                "{name}"
            );
        }
        assert_eq!(inflated(&[]), "");
        Ok(())
    }

    #[test]
    fn tags_give_their_language() {
        let cases = [
            ("en-US", Some(Language::English)),
            ("FR-ch", Some(Language::French)),
            ("es", Some(Language::Spanish)),
            ("de-DE", Some(Language::German)),
            ("de-AT", Some(Language::German)),
            ("de-CH", Some(Language::GermanSwiss)),
            ("de_LI", Some(Language::GermanSwiss)),
            ("it-IT", Some(Language::Italian)),
            ("pt-BR", Some(Language::Portuguese)),
            ("nl-NL", Some(Language::Dutch)),
            ("ru-RU", Some(Language::Russian)),
            ("pl-PL", Some(Language::Polish)),
            ("tr-TR", Some(Language::Turkish)),
            ("sv-SE", Some(Language::Swedish)),
            ("nb-NO", Some(Language::NorwegianBokmal)),
            ("no", Some(Language::NorwegianBokmal)),
            ("nn-NO", Some(Language::NorwegianNynorsk)),
            ("da-DK", Some(Language::Danish)),
            ("el-GR", Some(Language::Greek)),
            ("uk-UA", Some(Language::Ukrainian)),
            ("ja-JP", None),
        ];
        for (tag, expected) in cases {
            assert_eq!(Language::of_tag(tag), expected, "tag={tag}");
        }
        for &lang in ALL_LANGUAGES {
            assert_eq!(Language::of_tag(lang.tag()), Some(lang), "lang={lang:?}");
        }
    }

    #[test]
    fn a_list_gives_each_word_its_points() {
        let listed = read_list("# a comment\nab-bey\nabdominal\n\nmanoeu-vra-bil-ity\n");
        assert_eq!(listed.get("abbey").map(|p| p.to_vec()), Some(vec![2]));
        assert_eq!(listed.get("abdominal").map(|p| p.to_vec()), Some(vec![]));
        assert_eq!(
            listed.get("manoeuvrability").map(|p| p.to_vec()),
            Some(vec![6, 9, 12])
        );
    }

    #[test]
    fn a_listed_word_takes_the_patterns_points_only_near_its_end() {
        let tables = Tables {
            patterns: Patterns::read(
                "% hyphenmins:\n%     typesetting:\n%         left: 2\n%         right: 2\n\
                 \\patterns{\n1ba 1ca\n}\n",
            ),
            listed: read_list("xxba-xxba\n"),
        };
        assert_eq!(tables.points("xxcaxxba"), vec![2, 6]);
        assert_eq!(tables.points("xxbaxxba"), vec![4, 6]);
    }

    #[test]
    fn every_embedded_language_reads_and_hyphenates() {
        let samples = [
            (Language::English, "hyphenation"),
            (Language::French, "constitutionnel"),
            (Language::Spanish, "internacional"),
            #[cfg(feature = "extended-languages")]
            (Language::German, "Donaudampfschifffahrt"),
            #[cfg(feature = "extended-languages")]
            (Language::GermanSwiss, "Strassenbahn"),
            #[cfg(feature = "extended-languages")]
            (Language::Italian, "internazionale"),
            #[cfg(feature = "extended-languages")]
            (Language::Portuguese, "desenvolvimento"),
            #[cfg(feature = "extended-languages")]
            (Language::Dutch, "verantwoordelijkheid"),
            #[cfg(feature = "extended-languages")]
            (Language::Russian, "программирование"),
            #[cfg(feature = "extended-languages")]
            (Language::Polish, "międzynarodowy"),
            #[cfg(feature = "extended-languages")]
            (Language::Turkish, "İSTANBULLULAR"),
            #[cfg(feature = "extended-languages")]
            (Language::Swedish, "universitetet"),
            #[cfg(feature = "extended-languages")]
            (Language::NorwegianBokmal, "attende"),
            #[cfg(feature = "extended-languages")]
            (Language::NorwegianNynorsk, "attende"),
            #[cfg(feature = "extended-languages")]
            (Language::Danish, "uddannelse"),
            #[cfg(feature = "extended-languages")]
            (Language::Greek, "δημοκρατία"),
            #[cfg(feature = "extended-languages")]
            (Language::Ukrainian, "програмування"),
        ];
        let patterns = HyphenationPatterns::embedded();
        for (language, word) in samples {
            assert!(patterns.has(language), "{language:?} not embedded");
            let pts = patterns.points(language, word);
            assert!(!pts.is_empty(), "{language:?} gave no points for {word:?}");
        }
        assert_eq!(
            patterns.points(Language::English, "Hyphenation"),
            patterns.points(Language::English, "hyphenation")
        );
        assert_eq!(
            patterns.points(Language::English, "zzhyphenation"),
            patterns.pattern_points(Language::English, "zzhyphenation")
        );
        assert_eq!(HyphenationPatterns::default(), patterns);
    }

    #[cfg(feature = "extended-languages")]
    #[test]
    fn norwegian_bokmal_and_nynorsk_apply_distinct_exceptions() {
        // hyph-nb.tex: at-ten-de (2, 5); hyph-nn.tex: att-en-de (3, 5)
        let patterns = HyphenationPatterns::embedded();
        assert_eq!(
            patterns.points(Language::NorwegianBokmal, "attende"),
            vec![2, 5]
        );
        assert_eq!(
            patterns.points(Language::NorwegianNynorsk, "attende"),
            vec![3, 5]
        );
    }

    #[test]
    fn a_load_enforces_the_size_limit_and_refuses_a_file_without_patterns() {
        let mut patterns = HyphenationPatterns::empty();
        let huge = "a".repeat(MAX_PATTERN_BYTES + 1);
        assert_eq!(
            patterns.load(Language::Italian, &huge),
            Err(LoadError::TooLarge {
                bytes: MAX_PATTERN_BYTES + 1,
                limit: MAX_PATTERN_BYTES,
            })
        );
        assert_eq!(
            patterns.load(Language::Italian, "% empty\n"),
            Err(LoadError::Empty)
        );
        assert!(!patterns.has(Language::Italian));
        // An embedded language is already there: the load changes nothing.
        let mut embedded = HyphenationPatterns::embedded();
        assert_eq!(embedded.load(Language::English, ""), Ok(false));
        assert_eq!(embedded, HyphenationPatterns::embedded());
    }

    /// A pattern file of one pattern, which gives `xxaabbxx` a point after 4 letters.
    const ONE_PATTERN: &str = "\\patterns{\na1b\n}\n";

    #[test]
    fn a_load_changes_only_the_value_that_it_loads_into() {
        let mut loaded = HyphenationPatterns::empty();
        let other = HyphenationPatterns::empty();
        assert_eq!(
            loaded.points(Language::German, "xxaabbxx"),
            Vec::<usize>::new()
        );
        assert_eq!(loaded.load(Language::German, ONE_PATTERN), Ok(true));
        assert_eq!(loaded.load(Language::German, ONE_PATTERN), Ok(false));
        assert_eq!(loaded.points(Language::German, "xxaabbxx"), vec![4]);
        // Neither a value made before the load nor one made after it holds the patterns.
        for unloaded in [other, HyphenationPatterns::empty()] {
            assert!(!unloaded.has(Language::German));
            assert_eq!(
                unloaded.points(Language::German, "xxaabbxx"),
                Vec::<usize>::new()
            );
        }
    }

    #[test]
    fn a_clone_shares_the_loaded_tables_and_another_load_makes_its_own() {
        let mut loaded = HyphenationPatterns::empty();
        assert_eq!(loaded.load(Language::German, ONE_PATTERN), Ok(true));
        assert_eq!(loaded.clone(), loaded);
        let mut again = HyphenationPatterns::empty();
        assert_eq!(again.load(Language::German, ONE_PATTERN), Ok(true));
        assert_ne!(again, loaded);
    }
}
