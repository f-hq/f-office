//! The editor's palettes hold the colors of the design system's `tokens.json`, one for one.

use f_office_editor::theme::{DARK, LIGHT, Palette, Token};

const TOKENS: &str = include_str!("../../docs/design-system/tokens.json");

/// A color of the palette under its name in `tokens.json`.
type Field = (&'static str, fn(&Palette) -> Token);

const FIELDS: [Field; 20] = [
    ("ink", |p| p.ink),
    ("muted", |p| p.muted),
    ("accent", |p| p.accent),
    ("active", |p| p.active),
    ("hover", |p| p.hover),
    ("panel", |p| p.panel),
    ("bar", |p| p.bar),
    ("bg", |p| p.bg),
    ("line", |p| p.line),
    ("positive", |p| p.positive),
    ("negative", |p| p.negative),
    ("tone", |p| p.tone),
    ("wash", |p| p.wash),
    ("warm", |p| p.warm),
    ("warm-fill", |p| p.warm_fill),
    ("outline", |p| p.outline),
    ("paper", |p| p.paper),
    ("action", |p| p.action),
    ("action-ink", |p| p.action_ink),
    ("action-hover", |p| p.action_hover),
];

fn token(color: &serde_json::Value, theme: &str) -> Token {
    let text = color[theme].as_str().expect("a color of each theme");
    let hex = text.strip_prefix('#').expect("a color starts with #");
    Token::solid(u32::from_str_radix(hex, 16).expect("a color in hex"))
}

#[test]
fn the_palettes_are_the_design_tokens() {
    let tokens: serde_json::Value = serde_json::from_str(TOKENS).expect("tokens.json is JSON");
    let colors = tokens["color"].as_object().expect("the colors");
    assert_eq!(colors.len(), FIELDS.len(), "a color that the palette lacks");
    for (name, field) in FIELDS {
        let color = colors.get(name).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(field(&LIGHT), token(color, "light"), "light {name}");
        assert_eq!(field(&DARK), token(color, "dark"), "dark {name}");
    }
}
