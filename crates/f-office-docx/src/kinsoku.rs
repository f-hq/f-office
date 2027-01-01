//! East Asian line breaking (kinsoku): a line may break between two characters when one of
//! them is full-width, except before a character that cannot start a line or after one that
//! cannot end a line. The sets of those characters are the defaults of each language in
//! ECMA-376 Part 1, 17.3.1.16, or the document's own for one language. Each language also has the marks that Word lets stand past the
//! end of a line where they do not fit (hanging punctuation, `w:overflowPunct`), which F-Office
//! does not do; the layout only warns where Word would hang one.

#[cfg(test)]
use crate::character_class::CharacterClass;
use crate::character_class::{is_halfwidth_japanese, is_hangul};
use crate::ns::W;
use crate::props::{EastAsianLanguage, EastAsianScript};

/// Which adjacent non-space characters may break a line without a space between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharBreak {
    /// Where either side is a non-Hangul full-width CJK character (ideograph, kana, or CJK
    /// punctuation). Hangul wraps as words.
    CjkNonHangul,
    /// Where either side is any full-width East Asian character, including Hangul (Korean with
    /// `w:wordWrap` off).
    FullWidth,
    /// Between any two characters, including Latin and Hangul (non-Korean with `w:wordWrap` off).
    Any,
}

/// The characters that a document's settings keep off the start (`w:noLineBreaksBefore`) and the
/// end (`w:noLineBreaksAfter`) of a line in the text of one language. Together they replace that
/// language's default sets, so that a set that the settings leave out is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomKinsoku {
    script: EastAsianScript,
    no_start: String,
    no_end: String,
}

impl CustomKinsoku {
    /// The custom sets of the settings part `doc` with the root `root`, or `None` where it holds
    /// none that count: Word reads those of a language that it names in full, as it writes it, and
    /// none beside the strict Japanese sets (`w:strictFirstAndLastChars`).
    #[must_use]
    pub(crate) fn read(doc: &f_office_xml::Document, root: f_office_xml::NodeId) -> Option<Self> {
        if crate::on_off::child_off_only_for_0_or_false(doc, root, "strictFirstAndLastChars") {
            return None;
        }
        let sets = ["noLineBreaksBefore", "noLineBreaksAfter"].map(|name| {
            let node = doc.child(root, W, name)?;
            let script = match doc.attribute(node, Some(W), "lang")? {
                "ja-JP" => EastAsianScript::Japanese,
                "zh-CN" => EastAsianScript::Simplified,
                "zh-TW" => EastAsianScript::Traditional,
                "ko-KR" => EastAsianScript::Korean,
                _ => return None,
            };
            Some((script, doc.attribute(node, Some(W), "val")?))
        });
        let [before, after] = sets;
        let (script, _) = before.or(after)?;
        let [no_start, no_end] = [before, after].map(|set| {
            set.filter(|&(of, _)| of == script)
                .map_or_else(String::new, |(_, chars)| chars.to_owned())
        });
        Some(Self {
            script,
            no_start,
            no_end,
        })
    }
}

/// Per-glyph East Asian line-breaking context: its run's `w:lang/@w:eastAsia` and whether its
/// resolved `w:eastAsia` font is not Word's default `Times New Roman`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunBreak {
    /// The glyph's run `w:lang/@w:eastAsia`, when explicitly set.
    pub language: Option<EastAsianLanguage>,
    /// Whether the glyph's run resolves a `w:eastAsia` font other than `Times New Roman`.
    pub non_default_font: bool,
}

impl RunBreak {
    /// Whether this glyph's run names a specific Korean locale (`ko-KR`, `ko-Hang-KR`).
    const fn is_korean(self) -> bool {
        matches!(
            self.language,
            Some(EastAsianLanguage::Script(EastAsianScript::Korean))
        )
    }
}

/// The characters of one language that cannot start a line and those that cannot end one,
/// and the marks that Word lets stand past the end of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinsoku<'a> {
    no_start: &'a str,
    no_end: &'a str,
    /// The document's own sets, which text of their language follows.
    custom: Option<&'a CustomKinsoku>,
    /// The marks that Word lets stand past the end of a line where they do not fit, with
    /// `w:overflowPunct` on: the lists of each language in [MS-OI29500] 2.1.52, each a part of
    /// `no_start`, so that F-Office takes such a mark to the next line with the character
    /// before it.
    hanging: &'static str,
    char_break: CharBreak,
    /// Whether `w:kinsoku` is enabled so per-run East Asian languages enforce their `no_start` and
    /// `no_end` sets.
    restricted: bool,
    /// Whether `no_start` also forbids breaking immediately after a hyphen or dash (compatibility
    /// modes from 15 onward).
    hyphen_respects_no_start: bool,
    /// Whether East Asian breaking and per-run kinsoku activate per glyph only when the glyph's
    /// run has a non-default `w:eastAsia` font (compatibility modes 14+ when paragraph and
    /// document defaults name no East Asian language or font).
    by_run_font: bool,
}

impl<'a> Kinsoku<'a> {
    /// No restriction: a paragraph that turns kinsoku off (`w:kinsoku w:val="0"`) may break
    /// between any two characters that its character-break mode allows.
    /// No mark makes a word go to the next line, so none hangs.
    pub const FREE: Self = Self {
        no_start: "",
        no_end: "",
        custom: None,
        hanging: "",
        char_break: CharBreak::CjkNonHangul,
        restricted: false,
        hyphen_respects_no_start: false,
        by_run_font: false,
    };

    /// The default sets of a script's language.
    #[must_use]
    pub const fn of(script: EastAsianScript) -> Self {
        match script {
            EastAsianScript::Simplified => Self {
                no_start: "!%),.:;>?]}¢¨°·ˇˉ―‖’”…‰′″›℃∶、。〃〉》」』】〕〗〞︶︺︾﹀﹄﹚﹜﹞！＂％＇），．：；？］｀｜｝～￠",
                no_end: "$([{£¥·‘“〈《「『【〔〖〝﹙﹛﹝＄（．［｛￡￥",
                custom: None,
                hanging: "!%),.:;>?]}¢°·ˇ’”‰′″℃∶、。〃〉》」』】〕〗〞﹚﹜﹞！＂％＇），：；？］｝￠",
                char_break: CharBreak::CjkNonHangul,
                restricted: true,
                hyphen_respects_no_start: false,
                by_run_font: false,
            },
            EastAsianScript::Traditional => Self {
                no_start: "!),.:;?]}¢·–—’”•‥…‧′╴、。〉》」』】〕〞︰︱︳︴︶︸︺︼︾﹀﹂﹄﹏﹐﹑﹒﹔﹕﹖﹗﹚﹜﹞！），．：；？］｜｝､",
                no_end: "([{£¥‘“‵〈《「『【〔〝︵︷︹︻︽︿﹁﹃﹙﹛﹝（｛",
                custom: None,
                hanging: "!),.:;?]}’”′、。〉》」』】〕〞﹚﹜﹞！），．：；？］｝",
                char_break: CharBreak::CjkNonHangul,
                restricted: true,
                hyphen_respects_no_start: false,
                by_run_font: false,
            },
            EastAsianScript::Japanese => Self {
                no_start: "!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕゛゜ゝゞ・ヽヾ！％），．：；？］｝｡｣､･ﾞﾟ￠",
                no_end: "$([\\{£¥‘“〈《「『【〔＄（［｛｢￡￥",
                custom: None,
                hanging: ",.’”、。」』】），．］｝｡､",
                char_break: CharBreak::CjkNonHangul,
                restricted: true,
                hyphen_respects_no_start: false,
                by_run_font: false,
            },
            EastAsianScript::Korean => Self {
                no_start: "!%),.:;?]}¢°’”′″℃〉》」』】〕！％），．：；？］｝￠",
                no_end: "$([\\{£¥‘“〈《「『【〔＄（［｛￡￥￦",
                custom: None,
                hanging: "!%),.:;?]}¢°’”′″℃〉》」』】〕！％），．：；？］｝￠",
                char_break: CharBreak::CjkNonHangul,
                restricted: true,
                hyphen_respects_no_start: false,
                by_run_font: false,
            },
        }
    }

    /// The sets of a chart's text whose run names the language `language`, or `None` for a run
    /// that names none: Japanese text keeps the long mark and the small kana off the start of a
    /// line too, a run without a language breaks as Japanese text, and one in Korean or in a
    /// language that is not East Asian breaks beside each East Asian letter and mark.
    #[must_use]
    pub const fn of_chart_text(language: Option<EastAsianLanguage>) -> Self {
        let (no_start, no_end, script) = match language {
            Some(
                EastAsianLanguage::NonEastAsian
                | EastAsianLanguage::NeutralJapanese
                | EastAsianLanguage::NeutralKorean
                | EastAsianLanguage::Script(EastAsianScript::Korean),
            ) => return Self::FREE,
            Some(EastAsianLanguage::Script(script @ EastAsianScript::Simplified)) => (
                "!%),.:;>?]}¢¨·ˇˉ―—‖’”…‰′″›∶々、。〃〉》」』】〕〗︶︺︾﹀﹄﹚﹜﹞！＂＇），．：；？］｀｜｝～￠",
                "$([{£¥·‘“〈《「『【〔〖﹙﹛﹝（．［｛",
                script,
            ),
            Some(EastAsianLanguage::Script(script @ EastAsianScript::Traditional)) => (
                Self::of(script).no_start,
                "([{£¥‘“‵〈《「『【〔〝︵︷︹︻︽︿﹁﹃﹙﹛﹝（",
                script,
            ),
            Some(EastAsianLanguage::Script(EastAsianScript::Japanese)) | None => (
                "!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕゛゜ゝゞ・ヽヾ！％），．：；？］｝｡｣､･ﾞﾟ￠ーぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ",
                Self::of(EastAsianScript::Japanese).no_end,
                EastAsianScript::Japanese,
            ),
        };
        Self {
            no_start,
            no_end,
            ..Self::of(script)
        }
    }

    /// Alternate hanging punctuation set used when `w:useAltKinsokuLineBreakRules` is active
    /// in compatibility modes below 15 (Word for Windows).
    #[must_use]
    pub const fn alt_hanging(script: EastAsianScript) -> &'static str {
        match script {
            EastAsianScript::Simplified | EastAsianScript::Traditional => "!),.:;?]}",
            EastAsianScript::Japanese => ",.、。，．｡､",
            EastAsianScript::Korean => ",.，．",
        }
    }

    /// The same sets with the alternate hanging punctuation set of `script`.
    #[must_use]
    pub const fn with_alt_hanging(self, script: EastAsianScript) -> Self {
        Self {
            hanging: Self::alt_hanging(script),
            ..self
        }
    }

    /// The same sets with no mark that hangs: a paragraph that turns `w:overflowPunct` off.
    #[must_use]
    pub const fn without_hanging(self) -> Self {
        Self {
            hanging: "",
            ..self
        }
    }

    /// The same sets with the hanging punctuation set of `source` (used when `w:kinsoku` is off
    /// while `w:overflowPunct` stays on).
    #[must_use]
    pub const fn with_hanging_of(self, source: Self) -> Self {
        Self {
            hanging: source.hanging,
            ..self
        }
    }

    /// The same sets with the character-break mode `char_break`.
    #[must_use]
    pub const fn with_char_break(self, char_break: CharBreak) -> Self {
        Self { char_break, ..self }
    }

    /// Whether a line may break between any two characters ([`CharBreak::Any`]).
    #[must_use]
    pub fn breaks_any_word(self) -> bool {
        self.char_break == CharBreak::Any
    }

    /// Whether per-run East Asian languages enforce their `no_start`/`no_end` sets (`w:kinsoku`).
    #[must_use]
    pub const fn with_restricted(self, restricted: bool) -> Self {
        Self { restricted, ..self }
    }

    /// Whether `no_start` also prevents breaking immediately after a hyphen or dash.
    #[must_use]
    pub const fn with_hyphen_no_start(self, hyphen_respects_no_start: bool) -> Self {
        Self {
            hyphen_respects_no_start,
            ..self
        }
    }

    /// Gates East Asian breaking and per-run kinsoku per glyph on each run having a non-default
    /// `w:eastAsia` font (compatibility modes 14+ when paragraph and document defaults name no
    /// East Asian language or font).
    #[must_use]
    pub const fn with_by_run_font(self, by_run_font: bool) -> Self {
        Self {
            by_run_font,
            ..self
        }
    }

    /// Whether breaking immediately after a hyphen or dash before `ch` is forbidden by `no_start`.
    #[must_use]
    pub fn blocks_hyphen_before(self, before: RunBreak, after: RunBreak, ch: char) -> bool {
        self.hyphen_respects_no_start && self.for_glyph_pair(before, after).no_start.contains(ch)
    }

    /// The same sets with the document's own sets `custom`, which take the place of these where
    /// `script`, the script of the text, is theirs and `w:kinsoku` is enabled.
    #[must_use]
    pub fn with_custom(
        self,
        script: Option<EastAsianScript>,
        custom: Option<&'a CustomKinsoku>,
    ) -> Self {
        let own = custom.filter(|sets| self.restricted && script == Some(sets.script));
        Self {
            no_start: own.map_or(self.no_start, |sets| sets.no_start.as_str()),
            no_end: own.map_or(self.no_end, |sets| sets.no_end.as_str()),
            custom,
            ..self
        }
    }

    /// The characters that cannot start and those that cannot end a line of text of `script`: the
    /// document's own sets of that script, else its defaults.
    fn sets_of(self, script: EastAsianScript) -> (&'a str, &'a str) {
        match self.custom {
            Some(sets) if sets.script == script => (&sets.no_start, &sets.no_end),
            _ => {
                let sets = Kinsoku::of(script);
                (sets.no_start, sets.no_end)
            }
        }
    }

    /// Resolves `no_end` for the preceding glyph and `no_start` for the following glyph using each
    /// glyph's own run `w:lang w:eastAsia` setting when `w:kinsoku` is enabled.
    #[cfg(test)]
    #[must_use]
    pub fn for_pair(
        self,
        before: Option<EastAsianLanguage>,
        after: Option<EastAsianLanguage>,
    ) -> Self {
        self.for_glyph_pair(
            RunBreak {
                language: before,
                non_default_font: true,
            },
            RunBreak {
                language: after,
                non_default_font: true,
            },
        )
    }

    /// Whether `side` participates in East Asian breaking and per-run kinsoku under this rule.
    const fn side_active(self, side: RunBreak) -> bool {
        !self.by_run_font || side.non_default_font
    }

    /// Resolves either `no_start` (`pick = |s| s.0`) or `no_end` (`pick = |s| s.1`) for one side
    /// of a glyph pair.
    fn resolve_side(
        self,
        side: RunBreak,
        fallback: &'a str,
        pick: fn((&'a str, &'a str)) -> &'a str,
    ) -> &'a str {
        if !self.restricted || !self.side_active(side) {
            return "";
        }
        match side.language.and_then(EastAsianLanguage::kinsoku_script) {
            Some(script) => pick(self.sets_of(script)),
            None if side.language.is_some() => "",
            None => fallback,
        }
    }

    /// Resolves `no_end`, `no_start`, and per-run Korean `char_break` for adjacent glyphs using
    /// each glyph's [`RunBreak`] context.
    #[must_use]
    pub fn for_glyph_pair(self, before: RunBreak, after: RunBreak) -> Self {
        let no_end = self.resolve_side(before, self.no_end, |sets| sets.1);
        let no_start = self.resolve_side(after, self.no_start, |sets| sets.0);
        let both_active_korean = self.side_active(before)
            && before.is_korean()
            && self.side_active(after)
            && after.is_korean();
        let char_break = if self.char_break == CharBreak::Any && both_active_korean {
            CharBreak::FullWidth
        } else {
            self.char_break
        };
        Self {
            no_start,
            no_end,
            char_break,
            ..self
        }
    }

    /// The same sets with `no_start` and `no_end` cleared (keeping `char_break` and dash rules,
    /// used to detect when a word's first glyph was joined to the following glyph solely by
    /// kinsoku prohibition rules).
    #[must_use]
    pub const fn without_rules(self) -> Self {
        Self {
            no_start: "",
            no_end: "",
            ..self
        }
    }

    /// Whether Word lets `ch` stand past the end of a line where it does not fit.
    #[must_use]
    pub fn hangs(self, ch: char) -> bool {
        self.hanging.contains(ch)
    }

    /// Whether East Asian kinsoku forbids breaking across a space run separating `before` and
    /// `after`: either `before` cannot end a line (`no_end`) or `after` cannot start one
    /// (`no_start`), resolved using each glyph's [`RunBreak`] when `w:kinsoku` is on.
    #[must_use]
    pub(crate) fn forbids_break_across_spaces(
        self,
        before_side: RunBreak,
        before: char,
        after_side: RunBreak,
        after: char,
    ) -> bool {
        let pair = self.for_glyph_pair(before_side, after_side);
        pair.no_end.contains(before) || pair.no_start.contains(after)
    }

    /// Whether a line may break between two glyphs under this rule, applying `by_run_font` and
    /// per-run Korean whole-ideograph wrapping to each glyph's East Asian cell eligibility.
    #[must_use]
    pub(crate) fn breaks_glyphs(
        self,
        (before_ch, before_ea, before_side): (char, bool, RunBreak),
        (after_ch, after_ea, after_side): (char, bool, RunBreak),
    ) -> bool {
        let pair = self.for_glyph_pair(before_side, after_side);
        pair.breaks_resolved_glyphs(
            (before_ch, before_ea, before_side),
            (after_ch, after_ea, after_side),
        )
    }

    /// Same as [`Self::breaks_glyphs`] when `self` is already resolved by [`Self::for_glyph_pair`]
    /// (such as after [`Self::without_rules`]).
    #[must_use]
    pub(crate) fn breaks_resolved_glyphs(
        self,
        (before_ch, before_ea, before_side): (char, bool, RunBreak),
        (after_ch, after_ea, after_side): (char, bool, RunBreak),
    ) -> bool {
        let allow_side = |side: RunBreak| {
            (!self.by_run_font || side.non_default_font)
                && !(self.char_break == CharBreak::CjkNonHangul && side.is_korean())
        };
        let before_ea = (before_ea || is_halfwidth_japanese(before_ch)) && allow_side(before_side);
        let after_ea = (after_ea || is_halfwidth_japanese(after_ch)) && allow_side(after_side);
        breaks_between_cells_resolved(before_ch, before_ea, after_ch, after_ea, self)
    }
}

/// Whether a line may break between two characters that no space separates. Text without an
/// East Asian language (`kinsoku` is `None`) breaks only where Latin text does.
#[cfg(test)]
#[must_use]
pub fn breaks_between(before: char, after: char, kinsoku: Option<Kinsoku>) -> bool {
    breaks_between_cells(
        before,
        CharacterClass::FullWidthCell.contains(before),
        after,
        CharacterClass::FullWidthCell.contains(after),
        kinsoku,
    )
}

/// Whether a line may break between two glyphs given whether each occupies an East Asian cell
/// (either [`crate::character_class::CharacterClass::FullWidthCell`] or a non-halfwidth character
/// routed to the East Asian font slot).
#[must_use]
pub(crate) fn breaks_between_cells(
    before: char,
    before_ea: bool,
    after: char,
    after_ea: bool,
    kinsoku: Option<Kinsoku>,
) -> bool {
    let Some(kinsoku) = kinsoku else {
        return false;
    };
    let before_ea = before_ea || is_halfwidth_japanese(before);
    let after_ea = after_ea || is_halfwidth_japanese(after);
    breaks_between_cells_resolved(before, before_ea, after, after_ea, kinsoku)
}

fn breaks_between_cells_resolved(
    before: char,
    before_ea: bool,
    after: char,
    after_ea: bool,
    kinsoku: Kinsoku,
) -> bool {
    if before == '\u{00A0}' || after == '\u{00A0}' {
        return false;
    }
    // U+2010 HYPHEN and en dash (U+2013) never permit an East Asian line break immediately before
    // them, and em dash (U+2014) does not permit one in compatibility modes from 15 onward.
    let after_allows_before = after_ea
        && !matches!(after, '\u{2010}' | '\u{2013}')
        && !(after == '\u{2014}' && kinsoku.hyphen_respects_no_start);
    let allowed = match kinsoku.char_break {
        CharBreak::CjkNonHangul => {
            (before_ea && !is_hangul(before)) || (after_allows_before && !is_hangul(after))
        }
        CharBreak::FullWidth => before_ea || after_allows_before,
        CharBreak::Any => true,
    };
    allowed && !kinsoku.no_end.contains(before) && !kinsoku.no_start.contains(after)
}

#[cfg(test)]
mod tests {
    use super::{CharBreak, Kinsoku, breaks_between};
    use crate::props::EastAsianScript;

    #[test]
    fn breaks_between_east_asian_characters_but_not_inside_latin_or_hangul_words() {
        let japanese = Some(Kinsoku::of(EastAsianScript::Japanese));
        for (before, after, expected) in [
            ('日', '本', true),
            ('本', 'W', true),
            ('d', '日', true),
            ('W', 'o', false),
            ('가', '나', false),
            ('ㄱ', 'ㄴ', false),
            ('가', 'A', false),
            ('가', '日', true),
            ('･', '1', true),
            ('ｱ', 'a', true),
            ('1', 'ｱ', true),
            ('1', '･', false),
            ('a', '｢', true),
            ('｢', 'a', false),
        ] {
            assert_eq!(breaks_between(before, after, japanese), expected);
        }
    }

    #[test]
    fn word_wrap_off_breaks_full_width_in_korean_and_any_char_otherwise() {
        let korean_off =
            Some(Kinsoku::of(EastAsianScript::Korean).with_char_break(CharBreak::FullWidth));
        let zh_off = Some(Kinsoku::of(EastAsianScript::Simplified).with_char_break(CharBreak::Any));
        let free_off = Some(Kinsoku::FREE.with_char_break(CharBreak::Any));
        for (before, after, kinsoku, expected) in [
            ('가', '나', korean_off, true),
            ('日', '本', korean_off, true),
            ('타', '.', korean_off, false),
            ('a', 'b', korean_off, false),
            ('a', 'b', zh_off, true),
            ('가', '나', zh_off, true),
            ('o', '.', zh_off, false),
            ('타', '.', zh_off, false),
            ('o', '.', free_off, true),
            ('타', '.', free_off, true),
        ] {
            assert_eq!(breaks_between(before, after, kinsoku), expected);
        }
    }

    #[test]
    fn keeps_closing_marks_off_the_start_and_opening_marks_off_the_end() {
        let japanese = Some(Kinsoku::of(EastAsianScript::Japanese));
        assert!(!breaks_between('書', '」', japanese));
        assert!(!breaks_between('本', '、', japanese));
        assert!(!breaks_between('「', '日', japanese));
        // Japanese keeps small kana free to start a line unless strict rules apply.
        assert!(breaks_between('ン', 'ッ', japanese));
    }

    #[test]
    fn follows_the_language_and_the_kinsoku_switch() {
        // With kinsoku off, any break between full-width characters is allowed, and text
        // without an East Asian language breaks only where Latin text does.
        assert!(breaks_between('書', '」', Some(Kinsoku::FREE)));
        assert!(!breaks_between('日', '本', None));
        // The sets differ by language: Simplified Chinese keeps "〃" off the start, Korean
        // does not.
        let simplified = Some(Kinsoku::of(EastAsianScript::Simplified));
        let korean = Some(Kinsoku::of(EastAsianScript::Korean));
        assert!(!breaks_between('字', '〃', simplified));
        assert!(breaks_between('字', '〃', korean));
    }

    #[test]
    fn hangs_only_marks_that_cannot_start_a_line() {
        // [MS-OI29500] 2.1.52: the marks that hang are marks that cannot start a line, so a
        // word that ends with one goes to the next line whole where Word hangs the mark.
        for script in [
            EastAsianScript::Simplified,
            EastAsianScript::Traditional,
            EastAsianScript::Japanese,
            EastAsianScript::Korean,
        ] {
            let sets = Kinsoku::of(script);
            assert!(
                sets.hanging.chars().all(|ch| sets.no_start.contains(ch)),
                "{script:?}"
            );
            assert!(sets.hangs('，') && !sets.hangs('字'), "{script:?}");
            assert!(!sets.without_hanging().hangs('，'), "{script:?}");
        }
        // The lists differ by language: Korean hangs "!", Japanese does not.
        assert!(Kinsoku::of(EastAsianScript::Korean).hangs('!'));
        assert!(!Kinsoku::of(EastAsianScript::Japanese).hangs('!'));
        assert!(!Kinsoku::FREE.hangs('，'));
    }

    #[test]
    fn alt_hanging_sets_match_word_across_scripts() {
        let cases = [
            (EastAsianScript::Simplified, "!),.:;?]}", "%>’”，。、！"),
            (EastAsianScript::Traditional, "!),.:;?]}", "%>’”，。、！"),
            (EastAsianScript::Japanese, ",.、。，．｡､", "!):;」』】’”"),
            (EastAsianScript::Korean, ",.，．", "!):;、。｡､"),
        ];
        for (script, expected_hang, expected_wrap) in cases {
            let alt = Kinsoku::of(script).with_alt_hanging(script);
            assert!(expected_hang.chars().all(|ch| alt.hangs(ch)), "{script:?}");
            assert!(expected_wrap.chars().all(|ch| !alt.hangs(ch)), "{script:?}");
        }
    }

    /// Custom sets of Japanese in a settings part.
    const BEFORE: &str = r#"<w:noLineBreaksBefore w:lang="ja-JP" w:val=")、漢"/>"#;
    const AFTER: &str = r#"<w:noLineBreaksAfter w:lang="ja-JP" w:val="(「"/>"#;

    /// The custom sets of a settings part that holds `sets`.
    fn custom(sets: &str) -> Option<super::CustomKinsoku> {
        let xml = format!(r#"<w:settings xmlns:w="{}">{sets}</w:settings>"#, super::W);
        let limits = f_office_xml::Limits::default();
        let doc = f_office_xml::Document::parse(xml.as_bytes(), &limits).unwrap();
        super::CustomKinsoku::read(&doc, doc.root().unwrap())
    }

    /// Whether a line of a Japanese paragraph breaks between the two characters of `pair`, whose
    /// runs name `script`, where the settings hold `sets`.
    fn breaks_with(sets: &str, pair: (char, char), script: Option<EastAsianScript>) -> bool {
        let custom = custom(sets);
        let japanese = EastAsianScript::Japanese;
        let kinsoku = Kinsoku::of(japanese).with_custom(Some(japanese), custom.as_ref());
        let run = script.map(crate::props::EastAsianLanguage::Script);
        breaks_between(pair.0, pair.1, Some(kinsoku.for_pair(run, run)))
    }

    #[test]
    fn custom_sets_replace_the_defaults_of_their_language() {
        let both = format!("{AFTER}{BEFORE}");
        let pairs = [
            ('国', '、'),
            ('国', '・'),
            ('国', '漢'),
            ('国', '%'),
            ('「', '国'),
            ('（', '国'),
        ];
        for run in [None, Some(EastAsianScript::Japanese)] {
            let with = |sets: &str| pairs.map(|pair| breaks_with(sets, pair, run));
            assert_eq!(with(""), [false, false, true, false, false, false]);
            assert_eq!(with(&both), [false, true, false, true, false, true]);
            // The set that the settings leave out is empty.
            assert_eq!(with(BEFORE), [false, true, false, true, true, true]);
            assert_eq!(with(AFTER), [true, true, true, true, false, true]);
        }
        // Text of another language keeps its defaults.
        let simplified = Some(EastAsianScript::Simplified);
        assert!(!breaks_with(&both, ('国', '：'), simplified));
    }

    #[test]
    fn custom_sets_need_a_language_in_full_and_no_strict_sets() {
        let both = format!("{AFTER}{BEFORE}");
        assert_eq!(custom(&both.replace("ja-JP", "ja")), None);
        assert_eq!(custom(&format!("<w:strictFirstAndLastChars/>{both}")), None);
        // Without kinsoku no character is kept off a place.
        let sets = custom(&both);
        let free = Kinsoku::FREE.with_custom(Some(EastAsianScript::Japanese), sets.as_ref());
        assert!(breaks_between('国', '、', Some(free)));
    }

    #[test]
    fn for_pair_respects_per_run_east_asian_language() {
        use crate::props::EastAsianLanguage;
        let cn = Kinsoku::of(EastAsianScript::Simplified);
        let non_ea = Some(EastAsianLanguage::NonEastAsian);
        let ea_cn = Some(EastAsianLanguage::Script(EastAsianScript::Simplified));
        // Explicit non-East-Asian run language clears kinsoku no_start on the mark.
        assert!(breaks_between('癸', '、', Some(cn.for_pair(ea_cn, non_ea))));
        // Paragraph without EA script still applies a run's EA no_start when w:kinsoku is on.
        let free_restricted = Kinsoku::FREE.with_restricted(true);
        assert!(!breaks_between(
            '癸',
            '、',
            Some(free_restricted.for_pair(ea_cn, ea_cn))
        ));
        // With w:kinsoku off (restricted == false), a run's EA script does not re-enable no_start.
        assert!(breaks_between(
            '癸',
            '、',
            Some(Kinsoku::FREE.for_pair(ea_cn, ea_cn))
        ));
    }

    #[test]
    fn hyphen_no_start_blocks_only_when_enabled_and_in_no_start() {
        use super::RunBreak;
        use crate::props::EastAsianLanguage;
        let cn_m15 = Kinsoku::of(EastAsianScript::Simplified).with_hyphen_no_start(true);
        let cn_m14 = Kinsoku::of(EastAsianScript::Simplified).with_hyphen_no_start(false);
        let free_m15 = Kinsoku::FREE.with_hyphen_no_start(true);
        let unset = RunBreak {
            language: None,
            non_default_font: true,
        };
        let non_ea = RunBreak {
            language: Some(EastAsianLanguage::NonEastAsian),
            non_default_font: true,
        };
        for ch in ['，', '）', '。', ')'] {
            assert!(cn_m15.blocks_hyphen_before(unset, unset, ch));
            assert!(!cn_m14.blocks_hyphen_before(unset, unset, ch));
            assert!(!free_m15.blocks_hyphen_before(unset, unset, ch));
            assert!(!cn_m15.blocks_hyphen_before(unset, non_ea, ch));
        }
        assert!(!cn_m15.blocks_hyphen_before(unset, unset, '9'));
        assert!(!cn_m15.blocks_hyphen_before(unset, unset, 'a'));
    }

    #[test]
    fn east_asian_slot_symbols_and_dashes_follow_cell_break_rules() {
        use super::breaks_between_cells;
        let cn_m14 = Some(Kinsoku::of(EastAsianScript::Simplified).with_hyphen_no_start(false));
        let cn_m15 = Some(Kinsoku::of(EastAsianScript::Simplified).with_hyphen_no_start(true));
        let tw_m14 = Some(Kinsoku::of(EastAsianScript::Traditional).with_hyphen_no_start(false));
        let cases = [
            // EA-routed em dash breaks before in pre-mode-15 zh-CN, not in mode 15 or zh-TW,
            // and always breaks after.
            ('4', false, '\u{2014}', true, cn_m14, true),
            ('4', false, '\u{2014}', true, cn_m15, false),
            ('4', false, '\u{2014}', true, tw_m14, false),
            ('\u{2014}', true, '5', false, cn_m14, true),
            ('\u{2014}', true, '5', false, cn_m15, true),
            ('\u{2014}', true, '5', false, tw_m14, true),
            // U+2010 HYPHEN and en dash never break before even on the EA slot.
            ('4', false, '\u{2010}', true, cn_m14, false),
            ('4', false, '\u{2010}', true, cn_m15, false),
            ('4', false, '\u{2013}', true, cn_m14, false),
            ('4', false, '\u{2013}', true, cn_m15, false),
            // EA-routed symbols break before and after unless blocked by kinsoku.
            ('4', false, '\u{00D7}', true, cn_m14, true),
            ('\u{00D7}', true, '5', false, cn_m14, true),
            ('4', false, '\u{25CB}', true, cn_m15, true),
            ('4', false, '\u{201C}', true, cn_m14, true),
            ('\u{201C}', true, '5', false, cn_m14, false),
            ('4', false, '\u{201D}', true, cn_m14, false),
            ('\u{201D}', true, '5', false, cn_m14, true),
            // Middle dot is no_start + no_end in zh-CN, no_start only in zh-TW.
            ('4', false, '\u{00B7}', true, cn_m14, false),
            ('\u{00B7}', true, '5', false, cn_m14, false),
            ('\u{00B7}', true, '5', false, tw_m14, true),
            // Non-EA-routed symbols do not trigger EA breaks.
            ('4', false, '\u{00D7}', false, cn_m14, false),
            ('\u{00D7}', false, '5', false, cn_m14, false),
            // U+00A0 (no-break space) never breaks before or after a CJK character.
            ('\u{00A0}', false, '（', true, cn_m14, false),
            ('丁', true, '\u{00A0}', false, cn_m14, false),
            ('\u{00A0}', false, '戊', true, Some(Kinsoku::FREE), false),
        ];
        for (before, b_ea, after, a_ea, kinsoku, expected) in cases {
            assert_eq!(
                breaks_between_cells(before, b_ea, after, a_ea, kinsoku),
                expected,
                "before={before:?}({b_ea}) after={after:?}({a_ea}) kinsoku={kinsoku:?}"
            );
        }
    }

    #[test]
    fn forbids_break_across_spaces_for_no_end_and_no_start_only() {
        use super::RunBreak;
        let cn = Kinsoku::of(EastAsianScript::Simplified);
        let unset = RunBreak {
            language: None,
            non_default_font: true,
        };
        assert!(cn.forbids_break_across_spaces(unset, '：', unset, '。'));
        assert!(cn.forbids_break_across_spaces(unset, '：', unset, ')'));
        assert!(cn.forbids_break_across_spaces(unset, '（', unset, 'h'));
        assert!(cn.forbids_break_across_spaces(unset, '(', unset, 'h'));
        assert!(!cn.forbids_break_across_spaces(unset, '：', unset, '戊'));
        assert!(!Kinsoku::FREE.forbids_break_across_spaces(unset, '：', unset, '。'));
        assert!(!Kinsoku::FREE.forbids_break_across_spaces(unset, '（', unset, 'h'));
    }

    #[test]
    fn by_run_font_gates_cjk_breaks_kinsoku_and_korean_wrap_per_run() {
        use super::RunBreak;
        use crate::props::EastAsianLanguage;
        let side = |tag: &str, non_default_font| RunBreak {
            language: Some(EastAsianLanguage::of(tag)),
            non_default_font,
        };
        let mode15 = Kinsoku::FREE
            .with_restricted(true)
            .with_char_break(CharBreak::CjkNonHangul)
            .with_by_run_font(true);
        let kinsoku_off = mode15.with_restricted(false);
        let word_wrap_off = mode15.with_char_break(CharBreak::Any);
        let (default_zh, default_ko) = (side("zh-CN", false), side("ko-KR", false));
        let (calibri_zh, calibri_ja, calibri_ko, calibri_en) = (
            side("zh-CN", true),
            side("ja", true),
            side("ko-KR", true),
            side("en-CA", true),
        );
        let cases = [
            // Default w:eastAsia keeps ideographs whole even with zh-CN.
            (
                mode15,
                ('漢', true, default_zh),
                ('漢', true, default_zh),
                false,
            ),
            // Non-default w:eastAsia breaks ideographs and applies zh-CN kinsoku.
            (
                mode15,
                ('漢', true, calibri_zh),
                ('漢', true, calibri_zh),
                true,
            ),
            (
                mode15,
                ('漢', true, calibri_zh),
                ('、', true, calibri_zh),
                false,
            ),
            // Neutral `ja` and `en-CA` break ideographs without kinsoku.
            (
                mode15,
                ('漢', true, calibri_ja),
                ('、', true, calibri_ja),
                true,
            ),
            (
                mode15,
                ('漢', true, calibri_en),
                ('、', true, calibri_en),
                true,
            ),
            // Per-run `ko-KR` keeps Han ideographs whole when w:wordWrap is on.
            (
                mode15,
                ('漢', true, calibri_ko),
                ('漢', true, calibri_ko),
                false,
            ),
            // w:kinsoku="0" disables kinsoku while preserving CJK ideograph breaks.
            (
                kinsoku_off,
                ('漢', true, calibri_zh),
                ('、', true, calibri_zh),
                true,
            ),
            // w:wordWrap="0" breaks Latin in zh-CN/default-ko, keeps Latin whole and breaks Han in active ko-KR.
            (
                word_wrap_off,
                ('a', false, calibri_zh),
                ('b', false, calibri_zh),
                true,
            ),
            (
                word_wrap_off,
                ('a', false, calibri_ko),
                ('b', false, calibri_ko),
                false,
            ),
            (
                word_wrap_off,
                ('漢', true, calibri_ko),
                ('漢', true, calibri_ko),
                true,
            ),
            (
                word_wrap_off,
                ('漢', true, default_ko),
                ('漢', true, default_ko),
                true,
            ),
        ];
        for (rule, left, right, want) in cases {
            assert_eq!(
                rule.breaks_glyphs(left, right),
                want,
                "{left:?} -> {right:?}"
            );
        }
    }

    #[test]
    fn neutral_ja_and_ko_clear_kinsoku_in_for_pair() {
        use crate::props::EastAsianLanguage;
        let ja = Kinsoku::of(EastAsianScript::Japanese);
        for (tag, want_comma, want_dot, want_tw_comma) in [
            ("ja", false, false, false),
            ("ko", false, false, false),
            ("ja-JP", true, true, false),
            ("zh-Hant", true, false, true),
        ] {
            let lang = Some(EastAsianLanguage::of(tag));
            let pair = ja.for_pair(lang, lang);
            assert_eq!(pair.no_start.contains('、'), want_comma, "{tag}");
            assert_eq!(pair.no_start.contains('・'), want_dot, "{tag}");
            assert_eq!(pair.no_start.contains('﹑'), want_tw_comma, "{tag}");
        }
    }
}
