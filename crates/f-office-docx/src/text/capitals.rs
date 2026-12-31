//! The capitals that Word draws for text in capitals (`w:caps`) and small capitals (`w:smallCaps`).
//!
//! Word gives each small letter one capital letter or none. Two languages draw most capitals without
//! their accents, and two others have a capital İ for i.

use std::ops::RangeInclusive;

/// How the language of a run draws its capitals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Casing {
    /// Each capital with the accents of its small letter.
    #[default]
    Accented,
    /// The letters of [`UNACCENTED`] without their accents, as in French of France and Greek of
    /// Greece.
    Unaccented,
    /// The capital of i with a dot, as in Turkish and Azerbaijani.
    DottedI,
}

/// The language tags whose capitals have no accents. Other tags of the two languages, such as `fr` and
/// `fr-CA`, keep them.
const UNACCENTED_TAGS: [&str; 2] = ["fr-FR", "el-GR"];

/// The language tags whose capital of i has a dot. Other tags of the two languages, such as `tr-CY`
/// and `az-AZ`, have none.
const DOTTED_I_TAGS: [&str; 5] = ["tr", "tr-TR", "az", "az-Latn-AZ", "az-Cyrl-AZ"];

/// The letters that lose their accents, after the capital that they take.
const UNACCENTED: [(char, &str); 26] = [
    ('A', "àáâāăą"),
    ('C', "ćĉċč"),
    ('D', "ďđ"),
    ('E', "èéêēĕėęě"),
    ('G', "ĝğġģ"),
    ('H', "ĥħ"),
    ('I', "ìíîĩīĭį"),
    ('J', "ĵ"),
    ('K', "ķ"),
    ('L', "ĺļľŀł"),
    ('N', "ńņňŉŋ"),
    ('O', "òóôōŏő"),
    ('R', "ŕŗř"),
    ('S', "śŝşš"),
    ('T', "ţťŧ"),
    ('U', "ùúûũūŭůűų"),
    ('W', "ŵ"),
    ('Y', "ŷ"),
    ('Z', "źżž"),
    ('Α', "ά"),
    ('Ε', "έ"),
    ('Η', "ή"),
    ('Ι', "ί"),
    ('Ο', "ό"),
    ('Υ', "ύ"),
    ('Ω', "ώ"),
];

/// Small letters that Word leaves small although Unicode has a capital for them, beside those of
/// [`SMALL_RANGES`]. Many of these capitals came into Unicode later than the others.
const SMALL: &str = "µſƛɜɡɤɪɬɱɷɼʂʇᵹᶎẛ";

/// The stretches of small letters that Word leaves small.
const SMALL_RANGES: [RangeInclusive<char>; 13] = [
    'ȿ'..='ɀ',
    'ɐ'..='ɒ',
    'ɥ'..='ɦ',
    'ʝ'..='ʞ',
    'ͱ'..='ͽ',
    'ϗ'..='ϙ',
    'ϲ'..='ϻ',
    'ԕ'..='ԯ',
    'ა'..='ჿ',
    'ỻ'..='ỿ',
    'ἀ'..='ῼ',
    'ⅰ'..='ⅿ',
    'ⲁ'..='ꟿ',
];

impl Casing {
    /// Every way to draw capitals.
    pub(crate) const ALL: [Self; 3] = [Self::Accented, Self::Unaccented, Self::DottedI];

    /// The way of a run whose Latin text has the language `lang` (`w:lang w:val`).
    pub(crate) fn of(lang: Option<&str>) -> Self {
        let Some(lang) = lang else {
            return Self::Accented;
        };
        let is = |tags: &[&str]| tags.iter().any(|tag| tag.eq_ignore_ascii_case(lang));
        if is(&UNACCENTED_TAGS) {
            Self::Unaccented
        } else if is(&DOTTED_I_TAGS) {
            Self::DottedI
        } else {
            Self::Accented
        }
    }

    /// The capital of `ch`, or `ch` itself where Word draws no other letter for it.
    pub(crate) fn capital(self, ch: char) -> char {
        if ch.is_ascii() {
            return if self == Self::DottedI && ch == 'i' {
                'İ'
            } else {
                ch.to_ascii_uppercase()
            };
        }
        let unaccented = UNACCENTED
            .iter()
            .find(|(_, letters)| self == Self::Unaccented && letters.contains(ch));
        if let Some(&(capital, _)) = unaccented {
            return capital;
        }
        match ch {
            'ΐ' => 'Ϊ',
            'ΰ' => 'Ϋ',
            _ if SMALL.contains(ch) || SMALL_RANGES.iter().any(|range| range.contains(&ch)) => ch,
            _ => single(ch).unwrap_or(ch),
        }
    }
}

/// The capital of `ch` in Unicode's mapping when it is one character.
fn single(ch: char) -> Option<char> {
    let mut capitals = ch.to_uppercase();
    capitals.next().filter(|_| capitals.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::Casing;

    fn capitals(lang: Option<&str>, text: &str) -> String {
        let casing = Casing::of(lang);
        text.chars().map(|ch| casing.capital(ch)).collect()
    }

    #[test]
    fn french_of_france_and_greek_of_greece_draw_capitals_without_accents() {
        for lang in ["fr-FR", "el-GR", "FR-fr"] {
            let lang = Some(lang);
            assert_eq!(capitals(lang, "é è î ů đ ŉ"), "E E I U D N");
            assert_eq!(capitals(lang, "ç œ ñ ü ë å ÿ ế й"), "Ç Œ Ñ Ü Ë Å Ÿ Ế Й");
            assert_eq!(capitals(lang, "γενικά προϊόν ΐ Ά"), "ΓΕΝΙΚΑ ΠΡΟΪΟΝ Ϊ Ά");
        }
        for lang in [None, Some("fr-CA"), Some("fr"), Some("el"), Some("de-DE")] {
            assert_eq!(capitals(lang, "é ů γενικά"), "É Ů ΓΕΝΙΚΆ");
        }
    }

    #[test]
    fn turkish_and_azerbaijani_have_a_capital_i_with_a_dot() {
        for lang in ["tr-TR", "tr", "TR-tr", "az-Latn-AZ"] {
            assert_eq!(capitals(Some(lang), "i ı é"), "İ I É");
        }
        for lang in ["en-US", "tr-CY", "az-AZ"] {
            assert_eq!(capitals(Some(lang), "i ı"), "I I");
        }
    }

    #[test]
    fn a_letter_without_one_capital_letter_stays_small() {
        let same = "ß ŉ ǰ ﬁ µ ſ ა և ἀ ᾳ ὰ ⅳ ɐ ɤ ɼ ẛ ⲁ ꜳ";
        assert_eq!(capitals(None, same), same);
        assert_eq!(
            capitals(None, "ǆ ǅ ɔ я ա ς ⓐ ḁ ẕ ế ａ ⱡ"),
            "Ǆ Ǆ Ɔ Я Ա Σ Ⓐ Ḁ Ẕ Ế Ａ Ⱡ"
        );
    }
}
