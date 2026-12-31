//! Which dot a line of a frame exactly on half a dot takes (quirk `FrameTwips`).

use crate::layout::testing::{find, on_base_with, p, pass_with};
use crate::numbering::Numbering;
use crate::quirks::TwipLengthUnit;

/// The letters of the lines of a frame of the tests, one paragraph each.
const LETTERS: [char; 9] = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i'];

/// The baselines in dots of the lines of a frame placed from the page `y` twips down, of one
/// paragraph each of 1.5 lines in the fake font at 12.5 pt, whose lines are 375 twips, on a
/// device that adds lengths of whole twips in `unit`.
fn baselines(y: i64, unit: TwipLengthUnit) -> Vec<i64> {
    let paragraph = |letter: char| {
        format!(
            r#"<w:p><w:pPr><w:framePr w:w="3000" w:wrap="notBeside" w:vAnchor="page" w:hAnchor="page" w:x="1440" w:y="{y}"/><w:spacing w:before="0" w:after="0" w:line="360" w:lineRule="auto"/></w:pPr><w:r><w:rPr><w:sz w:val="25"/></w:rPr><w:t>{letter}</w:t></w:r></w:p>"#
        )
    };
    let body: String = LETTERS.iter().map(|&letter| paragraph(letter)).collect();
    let body = body + &p("z");
    let target = on_base_with(|profile| profile.with_variant(unit));
    let list = pass_with(&body, ("", Some(15)), None, Numbering::default(), target).list;
    LETTERS
        .iter()
        .map(|&letter| find(&list, letter).2)
        .collect()
}

/// How many dots each line moves on a device that adds lengths of whole twips in whole
/// 1/4,096 pt, whose frame's top starts the twips rest, against a device that adds them in
/// half-EMUs without a rest, for a frame `y` twips down the page.
fn moves(y: i64) -> Vec<i64> {
    baselines(y, TwipLengthUnit::Nearest4096ths)
        .into_iter()
        .zip(baselines(y, TwipLengthUnit::HalfEmus))
        .map(|(rest, exact)| rest - exact)
        .collect()
}

#[test]
fn moves_a_line_on_half_a_dot_up_below_a_top_held_above_its_place() {
    // A top of 1,443 twips is 295,526.4 of 1/4,096 pt, which the device holds as 295,526, 0.4
    // above its place. Lines of 375 twips, 76,800 of 1/4,096 pt, add no rest, and every fourth
    // line from the second lies on half a dot (1,443 + 375 is 1,818 twips, 757.5 dots).
    let moved = moves(1_443);
    assert!(
        moved.iter().all(|&dots| dots == 0 || dots == -1),
        "{moved:?}"
    );
    assert!(moved.contains(&-1), "{moved:?}");
}

#[test]
fn keeps_every_line_below_a_top_held_at_or_below_its_place() {
    // 1,440 twips is whole 1/4,096 pt, and 1,446 twips (296,140.8) is held 0.2 below its place:
    // a line on half a dot takes the dot down the page, as without the rest.
    for y in [1_440, 1_446] {
        assert_eq!(moves(y), vec![0; LETTERS.len()], "{y}");
    }
}
