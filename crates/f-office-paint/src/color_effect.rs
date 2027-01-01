//! Per-pixel color conversions applied to decoded straight RGBA image pixels.

use std::sync::Arc;

use crate::{ImageFormat, Rgb};

/// Whole percentage in DrawingML (`ST_FixedPercentage`): 100,000 = 100%.
const PERCENT_WHOLE: i32 = 100_000;

/// Per-channel matching tolerance for `ColorEffect::ColorChange` on JPEG images (both DrawingML
/// `useA="0"`/`"1"` and VML `chromakey`).
const JPEG_COLOR_CHANGE_TOLERANCE: u8 = 16;

/// Per-channel `abs_diff` matching tolerance for `ColorEffect::ColorChange`:
/// JPEG uses `16` across both DrawingML and VML; PNG and TIFF use `1` for DrawingML with
/// `useA="1"` and `0` otherwise; BMP, GIF, and other formats require an exact match.
const fn color_change_tolerance(format: ImageFormat, is_vml: bool, use_alpha: bool) -> u8 {
    match format {
        ImageFormat::Jpeg => JPEG_COLOR_CHANGE_TOLERANCE,
        ImageFormat::Png | ImageFormat::Tiff if !is_vml && use_alpha => 1,
        _ => 0,
    }
}

/// One per-pixel color effect applied to straight RGBA pixels of a decoded image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorEffect {
    /// Encoded RGB weighted by 0.2126, 0.7152 and 0.0722, truncated to a byte. Alpha unchanged.
    Gray709,
    /// Brightness (`bright`) and contrast (`contrast`), each in thousandths of a percent
    /// (`-100_000..=100_000`). Applies gain `g = 1 / (1 - C)` for `C >= 0` or `1 + C` for `C < 0`
    /// with affine channel map `v' = (v / 255 - 0.5 + B / 2) * g + 0.5 + B / 2`, clamped to
    /// `0..=255` and truncated. Alpha unchanged.
    Luminance {
        /// Brightness shift in thousandths of a percent.
        bright: i32,
        /// Contrast adjustment in thousandths of a percent.
        contrast: i32,
    },
    /// Thresholds encoded Rec. 709 luminance against `threshold` in thousandths of a percent
    /// (`0..=100_000`): channels become `255` when `lum >= threshold * 255`, else `0`. Alpha
    /// unchanged.
    BiLevel {
        /// Threshold in thousandths of a percent.
        threshold: i32,
    },
    /// Maps truncated Rec. 709 gray byte `g` linearly from `dark` (at `g = 0`) to `light` (at
    /// `g = 255`), rounding half-up per channel. Alpha unchanged.
    Duotone {
        /// Color mapped to black (`g = 0`).
        dark: Rgb,
        /// Color mapped to white (`g = 255`).
        light: Rgb,
    },
    /// Replaces pixels matching `from` with `to` (and sets alpha to `to_alpha` when `use_alpha`
    /// is true; matching tolerance depends on the image format and mode).
    ColorChange {
        /// Source color to match.
        from: Rgb,
        /// Replacement RGB color.
        to: Rgb,
        /// Replacement alpha byte used when `use_alpha` is true.
        to_alpha: u8,
        /// Whether replacement updates alpha and uses the alpha-enabled matching tolerance.
        use_alpha: bool,
    },
}

/// The color conversion of one use of an image. The format crate chooses it;
/// the output crates apply the same arithmetic without knowing the format.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageColor {
    /// Preserve decoded channels.
    #[default]
    Original,
    /// Encoded RGB weighted by 0.2126, 0.7152 and 0.0722, truncated to a byte.
    /// Alpha is unchanged. This is a channel conversion, not linear-light RGB.
    Gray709,
    /// One or more color effects applied in order (DrawingML rounding/truncation rules).
    Effects(Arc<[ColorEffect]>),
    /// One or more VML picture color effects applied in order: grayscale and luminance round
    /// half-up, a leading grayscale followed by luminance runs without intermediate byte
    /// rounding, and fractional source crops keep whole pixels.
    VmlEffects(Arc<[ColorEffect]>),
}

impl ImageColor {
    /// Builds an [`ImageColor`] from an ordered list of [`ColorEffect`]s, collapsing consecutive
    /// `Gray709` steps and normalizing empty and single-grayscale lists to [`Self::Original`] and
    /// [`Self::Gray709`].
    #[must_use]
    pub fn from_effects(effects: Vec<ColorEffect>) -> Self {
        let normalized = normalize_effects(effects);
        match normalized.as_slice() {
            [] => Self::Original,
            [ColorEffect::Gray709] => Self::Gray709,
            _ => Self::Effects(normalized.into()),
        }
    }

    /// Builds a VML [`ImageColor`] from an ordered list of [`ColorEffect`]s, collapsing
    /// consecutive `Gray709` steps and normalizing an empty list to [`Self::Original`].
    #[must_use]
    pub fn from_vml_effects(effects: Vec<ColorEffect>) -> Self {
        let normalized = normalize_effects(effects);
        if normalized.is_empty() {
            Self::Original
        } else {
            Self::VmlEffects(normalized.into())
        }
    }

    /// Whether these color effects follow VML picture crop and rounding rules.
    #[must_use]
    pub const fn is_vml(&self) -> bool {
        matches!(self, Self::VmlEffects(_))
    }

    /// Applies this conversion to straight RGBA pixels.
    pub fn apply(&self, rgba: &mut [u8]) {
        self.apply_for_format(ImageFormat::Png, rgba);
    }

    /// Applies this conversion to straight RGBA pixels using the `ColorChange` matching
    /// tolerance of `format`.
    pub(crate) fn apply_for_format(&self, format: ImageFormat, rgba: &mut [u8]) {
        match self {
            Self::Original => {}
            Self::Gray709 => apply_effect(ColorEffect::Gray709, format, rgba),
            Self::Effects(effects) => {
                for &effect in effects.iter() {
                    apply_effect(effect, format, rgba);
                }
            }
            Self::VmlEffects(effects) => apply_vml_effects(effects, format, rgba),
        }
    }
}

fn normalize_effects(effects: Vec<ColorEffect>) -> Vec<ColorEffect> {
    let mut normalized: Vec<ColorEffect> = Vec::with_capacity(effects.len());
    for effect in effects {
        if effect == ColorEffect::Gray709 && normalized.last() == Some(&ColorEffect::Gray709) {
            continue;
        }
        normalized.push(effect);
    }
    normalized
}

/// Rec. 709 weighted encoded-RGB luminance numerator out of `10_000 * 255`.
#[inline]
fn luma_10000(r: u8, g: u8, b: u8) -> u32 {
    2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b)
}

/// Truncated Rec. 709 gray byte.
#[inline]
fn gray709_byte(r: u8, g: u8, b: u8) -> u8 {
    u8::try_from(luma_10000(r, g, b) / 10_000).unwrap_or(u8::MAX)
}

/// Half-up rounded Rec. 709 gray byte.
#[inline]
fn gray709_byte_rounded(r: u8, g: u8, b: u8) -> u8 {
    u8::try_from((luma_10000(r, g, b) + 5_000) / 10_000).unwrap_or(u8::MAX)
}

/// Exact rational affine terms for [`ColorEffect::Luminance`].
enum LuminanceTerms {
    /// Infinite contrast step: output `255` when `2 * s * v >= rhs`, else `0`.
    Step { s: i128, rhs: i128 },
    /// Affine map `(2 * s * num_g * v + offset) / den`.
    Affine {
        s: i128,
        num_g: i128,
        den: i128,
        offset: i128,
    },
}

fn luminance_terms(bright: i32, contrast: i32) -> LuminanceTerms {
    let s = i128::from(PERCENT_WHOLE);
    let b = i128::from(bright.clamp(-PERCENT_WHOLE, PERCENT_WHOLE));
    let c = i128::from(contrast.clamp(-PERCENT_WHOLE, PERCENT_WHOLE));
    if c >= s {
        return LuminanceTerms::Step {
            s,
            rhs: 255 * (s - b),
        };
    }
    let (num_g, den_g) = if c >= 0 { (s, s - c) } else { (s + c, s) };
    LuminanceTerms::Affine {
        s,
        num_g,
        den: 2 * s * den_g,
        offset: 255 * (s * (den_g - num_g) + b * (den_g + num_g)),
    }
}

/// Builds a 256-entry channel lookup table for [`ColorEffect::Luminance`], truncating when
/// `round` is false (DrawingML) and rounding half-up when `round` is true (VML).
fn luminance_lut(bright: i32, contrast: i32, round: bool) -> [u8; 256] {
    let mut lut = [0u8; 256];
    match luminance_terms(bright, contrast) {
        LuminanceTerms::Step { s, rhs } => {
            for (idx, slot) in lut.iter_mut().enumerate() {
                let v = i128::try_from(idx).unwrap_or(0);
                *slot = if 2 * s * v >= rhs { u8::MAX } else { 0 };
            }
        }
        LuminanceTerms::Affine {
            s,
            num_g,
            den,
            offset,
        } => {
            let bias = if round { den / 2 } else { 0 };
            for (idx, slot) in lut.iter_mut().enumerate() {
                let v = i128::try_from(idx).unwrap_or(0);
                let num = 2 * s * num_g * v + offset;
                *slot = if num <= 0 {
                    0
                } else {
                    u8::try_from(((num + bias) / den).min(255)).unwrap_or(u8::MAX)
                };
            }
        }
    }
    lut
}

/// Builds a 256-entry RGB lookup table for [`ColorEffect::Duotone`].
fn duotone_lut(dark: Rgb, light: Rgb) -> [[u8; 3]; 256] {
    let mix = |c1: u8, c2: u8, g: u32| -> u8 {
        let v = (u32::from(c1) * (255 - g) + u32::from(c2) * g + 127) / 255;
        u8::try_from(v).unwrap_or(u8::MAX)
    };
    let mut lut = [[0u8; 3]; 256];
    for (idx, slot) in lut.iter_mut().enumerate() {
        let g = u32::try_from(idx).unwrap_or(0);
        *slot = [
            mix(dark.r, light.r, g),
            mix(dark.g, light.g, g),
            mix(dark.b, light.b, g),
        ];
    }
    lut
}

fn apply_vml_effects(effects: &[ColorEffect], format: ImageFormat, rgba: &mut [u8]) {
    let pixels = rgba.as_chunks_mut::<4>().0;
    let mut rest = effects;
    // When VML `chromakey` precedes `recolortarget`, match original RGB pixels before recoloring.
    while let [color_change @ ColorEffect::ColorChange { .. }, tail @ ..] = rest {
        apply_vml_effect(*color_change, format, pixels);
        rest = tail;
    }
    if let [
        ColorEffect::Gray709,
        ColorEffect::Luminance { bright, contrast },
        tail @ ..,
    ] = rest
    {
        apply_vml_gray_luminance(pixels, *bright, *contrast);
        for &effect in tail {
            apply_vml_effect(effect, format, pixels);
        }
        return;
    }
    if let [
        ColorEffect::Luminance { bright, contrast },
        ColorEffect::Duotone { dark, light },
        tail @ ..,
    ] = rest
    {
        let tail = apply_vml_recolor(pixels, Some((*bright, *contrast)), (*dark, *light), tail);
        for &effect in tail {
            apply_vml_effect(effect, format, pixels);
        }
        return;
    }
    if let [ColorEffect::Duotone { dark, light }, tail @ ..] = rest {
        let tail = apply_vml_recolor(pixels, None, (*dark, *light), tail);
        for &effect in tail {
            apply_vml_effect(effect, format, pixels);
        }
        return;
    }
    for &effect in rest {
        apply_vml_effect(effect, format, pixels);
    }
}

/// Applies VML `recolortarget` (represented as `ColorEffect::Duotone { dark: target, light: white }`)
/// using exact `i128` Rec. 709 weights `2125 / 7154 / 721` (out of `10_000`). When preceded by
/// `Luminance`, the luminance transform is applied unclamped before blending into `[dark, light]`
/// and clamping each channel to `0..=255`. An immediately following `Gray709` or `BiLevel` runs on
/// the unrounded blended RGB.
fn apply_vml_recolor<'a>(
    pixels: &mut [[u8; 4]],
    luminance: Option<(i32, i32)>,
    (dark, light): (Rgb, Rgb),
    rest: &'a [ColorEffect],
) -> &'a [ColorEffect] {
    const LUMA_SCALE: i128 = 10_000;
    const DEN_BASE: i128 = LUMA_SCALE * 255;
    let luma = |r: i128, g: i128, b: i128| 2125 * r + 7154 * g + 721 * b;
    let round_div = |num: i128, den: i128| -> u8 {
        if num <= 0 {
            0
        } else {
            u8::try_from(((num + den / 2) / den).min(255)).unwrap_or(u8::MAX)
        }
    };
    let terms = luminance.map(|(bright, contrast)| luminance_terms(bright, contrast));
    let (follow_gray, follow_bilevel, tail) = match rest {
        [ColorEffect::Gray709, tail @ ..] => (true, None, tail),
        [ColorEffect::BiLevel { threshold }, tail @ ..] => (false, Some(*threshold), tail),
        _ => (false, None, rest),
    };
    let dr = i128::from(dark.r);
    let dg = i128::from(dark.g);
    let db = i128::from(dark.b);
    let lr = i128::from(light.r) - dr;
    let lg = i128::from(light.g) - dg;
    let lb = i128::from(light.b) - db;
    for pixel in pixels {
        let g0 = luma(
            i128::from(pixel[0]),
            i128::from(pixel[1]),
            i128::from(pixel[2]),
        );
        let (t_num, t_den) = match &terms {
            None => (g0, DEN_BASE),
            Some(LuminanceTerms::Step { s, rhs }) => {
                if 2 * s * g0 >= rhs * LUMA_SCALE {
                    (1, 1)
                } else {
                    (0, 1)
                }
            }
            Some(LuminanceTerms::Affine {
                s,
                num_g,
                den,
                offset,
            }) => (2 * s * num_g * g0 + offset * LUMA_SCALE, den * DEN_BASE),
        };
        let max_chan = 255 * t_den;
        let r = (dr * t_den + lr * t_num).clamp(0, max_chan);
        let g = (dg * t_den + lg * t_num).clamp(0, max_chan);
        let b = (db * t_den + lb * t_num).clamp(0, max_chan);
        if follow_gray {
            let gray = round_div(luma(r, g, b), LUMA_SCALE * t_den);
            pixel[0] = gray;
            pixel[1] = gray;
            pixel[2] = gray;
        } else if let Some(threshold) = follow_bilevel {
            let out = if luma(r, g, b) * i128::from(PERCENT_WHOLE)
                >= i128::from(threshold) * 255 * LUMA_SCALE * t_den
            {
                u8::MAX
            } else {
                0
            };
            pixel[0] = out;
            pixel[1] = out;
            pixel[2] = out;
        } else {
            pixel[0] = round_div(r, t_den);
            pixel[1] = round_div(g, t_den);
            pixel[2] = round_div(b, t_den);
        }
    }
    tail
}

fn apply_vml_effect(effect: ColorEffect, format: ImageFormat, pixels: &mut [[u8; 4]]) {
    match effect {
        ColorEffect::Gray709 => {
            for pixel in pixels {
                let gray = gray709_byte_rounded(pixel[0], pixel[1], pixel[2]);
                pixel[0] = gray;
                pixel[1] = gray;
                pixel[2] = gray;
            }
        }
        ColorEffect::Luminance { bright, contrast } => {
            apply_luminance(pixels, bright, contrast, true);
        }
        ColorEffect::BiLevel { threshold } => apply_bilevel(pixels, threshold),
        ColorEffect::Duotone { dark, light } => apply_duotone(pixels, dark, light),
        ColorEffect::ColorChange {
            from,
            to,
            to_alpha,
            use_alpha,
        } => {
            let tol = color_change_tolerance(format, true, use_alpha);
            apply_color_change(pixels, from, to, to_alpha, use_alpha, tol);
        }
    }
}

/// Applies VML `grayscale` followed by `gain`/`blacklevel` without intermediate byte rounding,
/// rounding half-up once at the end.
fn apply_vml_gray_luminance(pixels: &mut [[u8; 4]], bright: i32, contrast: i32) {
    const LUMA_SCALE: i128 = 10_000;
    match luminance_terms(bright, contrast) {
        LuminanceTerms::Step { s, rhs } => {
            let scaled_rhs = rhs * LUMA_SCALE;
            for pixel in pixels {
                let luma = i128::from(luma_10000(pixel[0], pixel[1], pixel[2]));
                let v = if 2 * s * luma >= scaled_rhs {
                    u8::MAX
                } else {
                    0
                };
                pixel[0] = v;
                pixel[1] = v;
                pixel[2] = v;
            }
        }
        LuminanceTerms::Affine {
            s,
            num_g,
            den,
            offset,
        } => {
            let scaled_den = den * LUMA_SCALE;
            let scaled_offset = offset * LUMA_SCALE;
            let bias = scaled_den / 2;
            for pixel in pixels {
                let luma = i128::from(luma_10000(pixel[0], pixel[1], pixel[2]));
                let num = 2 * s * num_g * luma + scaled_offset;
                let v = if num <= 0 {
                    0
                } else {
                    u8::try_from(((num + bias) / scaled_den).min(255)).unwrap_or(u8::MAX)
                };
                pixel[0] = v;
                pixel[1] = v;
                pixel[2] = v;
            }
        }
    }
}

/// Applies one [`ColorEffect`] in place to straight RGBA pixels.
fn apply_effect(effect: ColorEffect, format: ImageFormat, rgba: &mut [u8]) {
    let pixels = rgba.as_chunks_mut::<4>().0;
    match effect {
        ColorEffect::Gray709 => apply_gray(pixels),
        ColorEffect::Luminance { bright, contrast } => {
            apply_luminance(pixels, bright, contrast, false);
        }
        ColorEffect::BiLevel { threshold } => apply_bilevel(pixels, threshold),
        ColorEffect::Duotone { dark, light } => apply_duotone(pixels, dark, light),
        ColorEffect::ColorChange {
            from,
            to,
            to_alpha,
            use_alpha,
        } => {
            let tol = color_change_tolerance(format, false, use_alpha);
            apply_color_change(pixels, from, to, to_alpha, use_alpha, tol);
        }
    }
}

fn apply_gray(pixels: &mut [[u8; 4]]) {
    for pixel in pixels {
        let gray = gray709_byte(pixel[0], pixel[1], pixel[2]);
        pixel[0] = gray;
        pixel[1] = gray;
        pixel[2] = gray;
    }
}

fn apply_luminance(pixels: &mut [[u8; 4]], bright: i32, contrast: i32, round: bool) {
    let lut = luminance_lut(bright, contrast, round);
    for pixel in pixels {
        for ch in pixel.iter_mut().take(3) {
            *ch = lut.get(usize::from(*ch)).copied().unwrap_or(*ch);
        }
    }
}

fn apply_bilevel(pixels: &mut [[u8; 4]], threshold: i32) {
    let thresh = u32::try_from(threshold.clamp(0, PERCENT_WHOLE)).unwrap_or(0);
    let rhs = thresh * 255;
    for pixel in pixels {
        let v = if luma_10000(pixel[0], pixel[1], pixel[2]) * 10 >= rhs {
            u8::MAX
        } else {
            0
        };
        pixel[0] = v;
        pixel[1] = v;
        pixel[2] = v;
    }
}

fn apply_duotone(pixels: &mut [[u8; 4]], dark: Rgb, light: Rgb) {
    let lut = duotone_lut(dark, light);
    for pixel in pixels {
        let gray = usize::from(gray709_byte(pixel[0], pixel[1], pixel[2]));
        let [r, g, b] = lut.get(gray).copied().unwrap_or([0, 0, 0]);
        pixel[0] = r;
        pixel[1] = g;
        pixel[2] = b;
    }
}

fn apply_color_change(
    pixels: &mut [[u8; 4]],
    from: Rgb,
    to: Rgb,
    to_alpha: u8,
    use_alpha: bool,
    tol: u8,
) {
    for pixel in pixels {
        if pixel[0].abs_diff(from.r) <= tol
            && pixel[1].abs_diff(from.g) <= tol
            && pixel[2].abs_diff(from.b) <= tol
        {
            pixel[0] = to.r;
            pixel[1] = to.g;
            pixel[2] = to.b;
            if use_alpha {
                pixel[3] = to_alpha;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ColorEffect, ImageColor};
    use crate::Rgb;

    #[test]
    fn normalizes_empty_and_repeated_grayscale_effects() {
        assert_eq!(ImageColor::from_effects(vec![]), ImageColor::Original);
        assert_eq!(
            ImageColor::from_effects(vec![ColorEffect::Gray709, ColorEffect::Gray709]),
            ImageColor::Gray709
        );
    }

    #[test]
    fn applies_washout_luminance_duotone_bilevel_and_color_change() {
        // Washout (+70% bright, -70% contrast) on black (0) -> 205, mid-gray (128) -> 243.
        let washout = ImageColor::from_effects(vec![ColorEffect::Luminance {
            bright: 70_000,
            contrast: -70_000,
        }]);
        let mut px = [0, 0, 0, 200, 128, 128, 128, 100];
        washout.apply(&mut px);
        assert_eq!(px, [205, 205, 205, 200, 243, 243, 243, 100]);

        // Duotone dark blue (31, 78, 121) to white (255, 255, 255) on gray 128 -> (143, 167, 188).
        let duo = ImageColor::from_effects(vec![ColorEffect::Duotone {
            dark: Rgb {
                r: 0x1F,
                g: 0x4E,
                b: 0x79,
            },
            light: Rgb::WHITE,
        }]);
        let mut dpx = [128, 128, 128, 180];
        duo.apply(&mut dpx);
        assert_eq!(dpx, [143, 167, 188, 180]);

        // BiLevel 50%: 127 -> 0, 128 -> 255, preserving alpha.
        let bi = ImageColor::from_effects(vec![ColorEffect::BiLevel { threshold: 50_000 }]);
        let mut bpx = [127, 127, 127, 90, 128, 128, 128, 90];
        bi.apply(&mut bpx);
        assert_eq!(bpx, [0, 0, 0, 90, 255, 255, 255, 90]);

        // ColorChange: white -> transparent with use_alpha=true matches 254 and 255, not 253.
        let cc = ImageColor::from_effects(vec![ColorEffect::ColorChange {
            from: Rgb::WHITE,
            to: Rgb::WHITE,
            to_alpha: 0,
            use_alpha: true,
        }]);
        let mut cpx = [253, 253, 253, 255, 254, 254, 254, 255, 255, 255, 255, 255];
        cc.apply(&mut cpx);
        assert_eq!(
            cpx,
            [253, 253, 253, 255, 255, 255, 255, 0, 255, 255, 255, 0]
        );
    }

    #[test]
    fn vml_effects_round_half_up_and_fuse_gray_with_luminance() {
        // Standalone Gray709: (0, 0, 10) has luma 0.722 -> DrawingML truncates to 0, VML rounds to 1.
        let mut dml_gray = [0, 0, 10, 255];
        ImageColor::Gray709.apply(&mut dml_gray);
        assert_eq!(dml_gray, [0, 0, 0, 255]);

        let mut vml_gray = [0, 0, 10, 255];
        let vml_g = ImageColor::from_vml_effects(vec![ColorEffect::Gray709]);
        assert!(vml_g.is_vml());
        vml_g.apply(&mut vml_gray);
        assert_eq!(vml_gray, [1, 1, 1, 255]);

        // Standalone Luminance washout (+70% bright, -70% contrast): v=8 -> 207.4 -> 207, v=128 -> 243.4 -> 243,
        // v=15 -> 209.5 -> 209 (trunc) vs 210 (round).
        let wash = vec![ColorEffect::Luminance {
            bright: 70_000,
            contrast: -70_000,
        }];
        let mut dml_lum = [15, 128, 152, 200];
        ImageColor::from_effects(wash.clone()).apply(&mut dml_lum);
        assert_eq!(dml_lum, [209, 243, 250, 200]);

        let mut vml_lum = [15, 128, 152, 200];
        ImageColor::from_vml_effects(wash).apply(&mut vml_lum);
        assert_eq!(vml_lum, [210, 244, 251, 200]);

        // Fused VML Gray709 -> Luminance avoids intermediate byte rounding:
        // (0, 0, 10) -> gray 0.722 -> 205.49 -> 205 (intermediate round to 1 would give 206).
        // (168, 148, 178) -> gray 154.42 -> 251.60 -> 252 (intermediate round to 154 would give 251).
        let vml_fused = ImageColor::from_vml_effects(vec![
            ColorEffect::Gray709,
            ColorEffect::Luminance {
                bright: 70_002,
                contrast: -70_000,
            },
        ]);
        let mut fused_px = [0, 0, 10, 255, 168, 148, 178, 180];
        vml_fused.apply(&mut fused_px);
        assert_eq!(fused_px, [205, 205, 205, 255, 252, 252, 252, 180]);
    }

    #[test]
    fn color_change_tolerance_matches_format_and_mode() {
        use crate::ImageFormat;

        let make = |use_alpha| ColorEffect::ColorChange {
            from: Rgb {
                r: 128,
                g: 128,
                b: 128,
            },
            to: Rgb {
                r: 0,
                g: 200,
                b: 50,
            },
            to_alpha: 0,
            use_alpha,
        };
        let dml_a1 = ImageColor::from_effects(vec![make(true)]);
        let dml_a0 = ImageColor::from_effects(vec![make(false)]);
        let vml_ck = ImageColor::from_vml_effects(vec![make(true)]);

        let check = |color: &ImageColor, format, use_alpha, expected_tol: u8| {
            let mut inside = [128 - expected_tol, 128 + expected_tol, 128, 255];
            color.apply_for_format(format, &mut inside);
            assert_eq!(
                inside,
                [0, 200, 50, if use_alpha { 0 } else { 255 }],
                "{format:?} tol={expected_tol} use_alpha={use_alpha} inside"
            );
            let mut outside = [127 - expected_tol, 128, 128, 255];
            let orig = outside;
            color.apply_for_format(format, &mut outside);
            assert_eq!(
                outside, orig,
                "{format:?} tol={expected_tol} use_alpha={use_alpha} outside"
            );
        };

        for (format, tol_a1, tol_a0, tol_vml) in [
            (ImageFormat::Jpeg, 16, 16, 16),
            (ImageFormat::Png, 1, 0, 0),
            (ImageFormat::Tiff, 1, 0, 0),
            (ImageFormat::Bmp, 0, 0, 0),
            (ImageFormat::Gif, 0, 0, 0),
        ] {
            check(&dml_a1, format, true, tol_a1);
            check(&dml_a0, format, false, tol_a0);
            check(&vml_ck, format, true, tol_vml);
        }
    }

    #[test]
    fn vml_recolor_uses_unclamped_luminance_and_chromakey_before_recolor() {
        let white = Rgb {
            r: 255,
            g: 255,
            b: 255,
        };
        // Rec. 709 (0.2125, 0.7154, 0.0721) separates pure green/magenta on #804020.
        let recolor = ImageColor::from_vml_effects(vec![ColorEffect::Duotone {
            dark: Rgb {
                r: 0x80,
                g: 0x40,
                b: 0x20,
            },
            light: white,
        }]);
        let mut green_and_magenta = [0, 255, 0, 255, 255, 0, 255, 255];
        recolor.apply(&mut green_and_magenta);
        assert_eq!(green_and_magenta, [219, 201, 192, 255, 164, 118, 95, 255]);

        // Fused recolor -> grayscale matches without intermediate byte rounding.
        let recolor_gray = ImageColor::from_vml_effects(vec![
            ColorEffect::Duotone {
                dark: Rgb { r: 255, g: 0, b: 0 },
                light: white,
            },
            ColorEffect::Gray709,
        ]);
        let mut blue_and_magenta = [0, 0, 255, 255, 255, 0, 255, 255];
        recolor_gray.apply(&mut blue_and_magenta);
        assert_eq!(blue_and_magenta, [69, 69, 69, 255, 111, 111, 111, 255]);

        // Unclamped luminance (gain=2.0 -> contrast=50%) before recolor darkens below target.
        let lum_recolor = ImageColor::from_vml_effects(vec![
            ColorEffect::Luminance {
                bright: 0,
                contrast: 50_000,
            },
            ColorEffect::Duotone {
                dark: Rgb {
                    r: 0xab,
                    g: 0xcd,
                    b: 0xef,
                },
                light: white,
            },
        ]);
        let mut dark = [5, 5, 5, 255, 0, 0, 255, 255];
        lum_recolor.apply(&mut dark);
        assert_eq!(dark, [132, 182, 232, 255, 141, 187, 233, 255]);

        // Leading chromakey matches original RGB pixels before recoloring.
        let ck_recolor = ImageColor::from_vml_effects(vec![
            ColorEffect::ColorChange {
                from: Rgb { r: 0, g: 0, b: 255 },
                to: Rgb { r: 0, g: 0, b: 255 },
                to_alpha: 0,
                use_alpha: true,
            },
            ColorEffect::Duotone {
                dark: Rgb { r: 255, g: 0, b: 0 },
                light: white,
            },
        ]);
        let mut px = [0, 0, 255, 255, 255, 18, 18, 255];
        ck_recolor.apply(&mut px);
        assert_eq!(px[3], 0);
        assert_eq!(&px[4..8], &[255, 68, 68, 255]);
    }
}
