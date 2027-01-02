use super::{BUILT_IN, Guides, Operand, values};
use f_office_units::fixed::ONE;

/// The value of the last of `guides`, each a name and a formula, in a shape of `size` EMUs,
/// or `None` when a guide has none.
fn last(guides: &[(&str, &str)], size: [i128; 2]) -> Option<i128> {
    let mut list = Guides::default();
    for (name, formula) in guides {
        list.add(name, formula).unwrap();
    }
    values(&list.into_formulas(), size.map(|side| side * ONE))
        .and_then(|all| all.last().copied()?.to_limited())
}

/// The value of one formula in a shape 600 wide and 400 high.
fn formula(text: &str) -> i128 {
    last(&[("g", text)], [600, 400]).unwrap()
}

/// Whether the value `a` is `b` 65,536ths of a unit, to 4 of them.
fn near(a: i128, b: i128) -> bool {
    (a - b).abs() <= 4
}

/// Whether the value `a` is the whole number `b`.
fn whole(a: i128, b: i128) -> bool {
    near(a, b * ONE)
}

#[test]
fn computes_each_formula_of_the_standard() {
    for (text, want) in [
        ("*/ 3 4 2", 6),
        ("+- 3 4 2", 5),
        ("+/ 3 5 2", 4),
        ("?: 1 7 9", 7),
        ("?: 0 7 9", 9),
        ("?: -1 7 9", 9),
        ("abs -5", 5),
        // The angle of a point in its own quarter, in 60,000ths of a degree.
        ("at2 1 1", 2_700_000),
        ("at2 -1 0", 10_800_000),
        ("at2 0 -1", -5_400_000),
        // cat2 and sat2 take the angle of (y, z) in its quarter: (-1, 0) points left.
        ("cat2 10 -1 0", -10),
        ("cat2 10 0 0", 10),
        ("sat2 10 0 0", 0),
        ("cos 10 10800000", -10),
        ("sin 10 5400000", 10),
        ("tan 10 2700000", 10),
        ("max 3 4", 4),
        ("min 3 4", 3),
        ("mod 2 3 6", 7),
        ("pin 0 5 10", 5),
        ("pin 0 -5 10", 0),
        ("pin 0 15 10", 10),
        ("sqrt 16", 4),
        ("val -8333", -8333),
    ] {
        assert!(whole(formula(text), want), "{text}");
    }
    // 10 ÷ √2 is 463,410.16 65,536ths.
    assert!(near(formula("sat2 10 1 1"), 463_410));
}

#[test]
fn divides_by_zero_to_zero() {
    assert_eq!(formula("*/ 3 4 0"), 0);
    assert_eq!(formula("+/ 3 4 0"), 0);
    assert_eq!(formula("tan 10 5400000"), 0);
}

#[test]
fn has_no_value_beyond_its_limit_or_for_the_root_of_a_value_below_zero() {
    let huge = "*/ 27273042316900 27273042316900 1";
    assert_eq!(last(&[("g", huge)], [600, 400]), None);
    assert_eq!(last(&[("g", "sqrt -1")], [600, 400]), None);
    assert_eq!(last(&[("g", "sqrt -1"), ("h", "val 3")], [600, 400]), None);
}

#[test]
fn gives_the_built_in_guides_of_the_shape_size() {
    let value = |name: &str| formula(&format!("val {name}"));
    for (name, want) in [
        ("w", 600),
        ("r", 600),
        ("h", 400),
        ("b", 400),
        ("l", 0),
        ("t", 0),
        ("hc", 300),
        ("vc", 200),
        ("ss", 400),
        ("ls", 600),
        ("wd2", 300),
        ("wd10", 60),
        ("ssd16", 25),
        ("cd4", 5_400_000),
        ("3cd4", 16_200_000),
        ("7cd8", 18_900_000),
    ] {
        assert_eq!(value(name), want * ONE, "{name}");
    }
    // 18.75, 400 ÷ 3 rounded to a 65,536th, and 12.5.
    assert_eq!(value("wd32"), 1_228_800);
    assert_eq!(value("hd3"), 8_738_133);
    assert_eq!(value("ssd32"), 819_200);
    assert_eq!(BUILT_IN.len(), 37);
}

#[test]
fn reads_a_guide_after_the_guides_that_it_names_and_the_last_of_one_name() {
    let guides = [
        ("adj", "val 25000"),
        ("a", "pin 0 adj 50000"),
        ("x1", "*/ ss a 100000"),
        ("x1", "+- x1 1 0"),
        ("y", "+- r 0 x1"),
    ];
    assert_eq!(last(&guides, [600, 400]), Some((600 - 101) * ONE));
    // A guide of the name of a built-in guide hides it for the guides after it.
    assert_eq!(
        last(&[("w", "val 7"), ("g", "*/ w 2 1")], [600, 400]),
        Some(14 * ONE)
    );
}

#[test]
fn refuses_a_formula_that_does_not_read() {
    let mut guides = Guides::default();
    for text in [
        "",
        "val",
        "*/ 1 2",
        "add 1 2 3",
        "val later",
        "val 1.5",
        "val 27273042316901",
    ] {
        assert_eq!(guides.add("g", text), None, "{text:?}");
    }
    assert_eq!(guides.add("g", " val  27273042316900 "), Some(()));
}

#[test]
fn leaves_out_the_words_after_the_arguments_and_reads_an_operand() {
    let mut guides = Guides::default();
    assert_eq!(guides.add("g", "val 1"), Some(()));
    // Words after the arguments are left out, as in the standard's `circularArrow`.
    assert_eq!(guides.add("h", "+- g 0 g 0"), Some(()));
    assert_eq!(last(&[("h", "+- 5 0 2 0")], [1, 1]), Some(3 * ONE));
    assert_eq!(guides.operand("g"), Some(Operand::Guide(BUILT_IN.len())));
    assert_eq!(guides.operand("-3"), Some(Operand::Number(-3)));
    assert_eq!(guides.operand("nothing"), None);
}

#[test]
fn keeps_degree_four_intermediates_exact_beyond_fixed_limit() {
    // `(10^10)^4 / (10^10)^2 = (10^10)^2`, and taking sqrt yields `10^10` even though
    // `q5 = 10^20` is far above `fixed::LIMIT` (~1.4e14).
    let guides = [
        ("a", "val 10000000000"),
        ("a2", "*/ a a 1"),
        ("q5", "*/ a2 a2 1"),
        ("q6", "*/ q5 1 1"),
        ("s", "sqrt q6"),
        ("back", "*/ s 1 a"),
    ];
    assert_eq!(last(&guides, [1, 1]), Some(10_000_000_000 * ONE));
    // Dividing a huge intermediate directly by a small value still fails the output limit.
    let huge = [("a", "val 10000000000"), ("a2", "*/ a a 1")];
    assert_eq!(last(&huge, [1, 1]), None);
    // Exercises the U512 slow path with operands well beyond `i128` (`> 2^127`).
    let wide_chain = [
        ("a", "val 10000000000000"),
        ("b", "*/ a a 1"),
        ("c", "*/ b b 1"),
        ("d", "*/ c 1 b"),
        ("e", "*/ d 1 a"),
    ];
    assert_eq!(last(&wide_chain, [1, 1]), Some(10_000_000_000_000 * ONE));
}

#[test]
fn wide_mul_div_handles_full_width_and_sqrt_boundaries() {
    use super::wide::{U256, U512, Wide};
    let one = Wide::from_i128(1);
    let max_u256 = U256([u64::MAX; 4]);
    let big_den = U256([0, 0, 0, 1u64 << 63]); // 2^255
    // (2^255 * 2 + 2^254) / 2^255 = 2.5 -> rounds half away from 0 to 3.
    let num = max_u256.mul_wide(U256([1, 0, 0, 0]));
    assert_eq!(num.div_round_u256(max_u256), Some(U256([1, 0, 0, 0])));
    let two_half = U512([0, 0, 0, 1u64 << 62, 1, 0, 0, 0]); // 2^256 + 2^254
    assert_eq!(two_half.div_round_u256(big_den), Some(U256([3, 0, 0, 0])));
    // Exact floor square root of `(2^256 - 1)^2` and `(2^256 - 1)^2 + 1`.
    let sq = max_u256.mul_wide(max_u256);
    assert_eq!(sq.isqrt(), max_u256);
    assert_eq!(
        sq.add_checked(U512([1, 0, 0, 0, 0, 0, 0, 0]))
            .unwrap()
            .isqrt(),
        max_u256
    );
    assert_eq!(Wide::from_i128(-5).rem_euclid_positive(3), 1);
    assert_eq!(
        one.neg()
            .mul_div_round(Wide::from_i128(3), Wide::from_i128(-2)),
        Some(Wide::from_i128(2))
    );
    assert_eq!(Wide::from_i128(i128::MIN).to_i128(), Some(i128::MIN));
}

#[test]
fn wide_mul_div_avoids_i128_min_div_neg_one_overflow() {
    use super::wide::Wide;
    let min = Wide::from_i128(i128::MIN);
    assert_eq!(min.to_limited(), None);
    let neg_one = Wide::from_i128(-1);
    let pos_2_127 = min
        .mul_div_round(Wide::from_i128(1), neg_one)
        .expect("2^127 fits in Wide");
    assert_eq!(pos_2_127.to_i128(), None);
    assert_eq!(pos_2_127.to_limited(), None);
    // Dividing 2^127 by 2^120 yields 128 exactly.
    let back = pos_2_127.mul_div_round(Wide::from_i128(1), Wide::from_i128(1i128 << 120));
    assert_eq!(back, Some(Wide::from_i128(128)));

    // Four guides whose intermediate product is `i128::MIN` divided by `-1`.
    let crafted = [
        ("a", "*/ 1073741824 1073741824 1"),
        ("b", "*/ -34359738368 1 1"),
        ("c", "*/ -1 1 65536"),
        ("d", "*/ a b c"),
    ];
    assert_eq!(last(&crafted, [600, 400]), None);
    // Scaling the 2^127 result back inside `fixed::LIMIT` succeeds cleanly.
    let scaled_back = [
        ("a", "*/ 1073741824 1073741824 1"),
        ("b", "*/ -34359738368 1 1"),
        ("c", "*/ -1 1 65536"),
        ("d", "*/ a b c"),
        ("e", "*/ d 1 a"),
        ("f", "*/ e 1 65536"),
    ];
    assert_eq!(last(&scaled_back, [600, 400]), Some(34_359_738_368 * ONE));
}
