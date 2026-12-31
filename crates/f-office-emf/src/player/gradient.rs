//! Rasterization of `EMR_GRADIENTFILL` linear gradient rectangles into BMP images.

use f_office_paint::{Image, Rgb};

use super::Player;
use crate::command::{GradientMesh, GradientVertex};
use crate::geometry::{Part, Rectangle};
use crate::{RecordType, dib};

/// Number of linear interpolation steps for axis-aligned gradient rectangles.
const LINEAR_STEPS: i32 = 256;

impl Player {
    /// Plays `EMR_GRADIENTFILL` by rendering each horizontal or vertical gradient rectangle into a
    /// BMP image. Triangle meshes (`GRADIENT_FILL_TRIANGLE`) are skipped without stopping later
    /// records, matching Word for Windows.
    pub(super) fn gradient_fill(
        &mut self,
        vertices: &[GradientVertex],
        mesh: &GradientMesh,
        record: RecordType,
    ) -> Option<()> {
        match mesh {
            GradientMesh::RectH(rects) => self.gradient_rects(vertices, rects, true, record),
            GradientMesh::RectV(rects) => self.gradient_rects(vertices, rects, false, record),
            GradientMesh::Triangle(_) => Some(()),
        }
    }

    fn gradient_rects(
        &mut self,
        vertices: &[GradientVertex],
        rects: &[(usize, usize)],
        horizontal: bool,
        record: RecordType,
    ) -> Option<()> {
        for &(a, b) in rects {
            let (v0, v1) = (*vertices.get(a)?, *vertices.get(b)?);
            self.gradient_rect(v0, v1, horizontal, record)?;
        }
        Some(())
    }

    /// Renders one horizontal (`horizontal = true`) or vertical linear gradient rectangle.
    fn gradient_rect(
        &mut self,
        v0: GradientVertex,
        v1: GradientVertex,
        horizontal: bool,
        record: RecordType,
    ) -> Option<()> {
        let corners = Rectangle {
            left: v0.point.x.min(v1.point.x),
            top: v0.point.y.min(v1.point.y),
            right: v0.point.x.max(v1.point.x),
            bottom: v0.point.y.max(v1.point.y),
        };
        if corners.right <= corners.left || corners.bottom <= corners.top {
            return Some(());
        }
        let reversed = if horizontal {
            v0.point.x > v1.point.x
        } else {
            v0.point.y > v1.point.y
        };
        let (start, end) = if reversed {
            (v1.color, v0.color)
        } else {
            (v0.color, v1.color)
        };
        let pixels = linear_bgra(start, end, LINEAR_STEPS);
        let (width, height) = if horizontal {
            (LINEAR_STEPS, 1)
        } else {
            (1, LINEAR_STEPS)
        };
        let image = Image::new(dib::with_alpha(width, -height, &pixels)?);
        let full = Part {
            x: 0,
            y: 0,
            width,
            height,
        };
        self.place_image(corners, (image, full, None), record)
    }
}

/// Linearly interpolates `steps` opaque BGRA pixels from `start` to `end`.
fn linear_bgra(start: Rgb, end: Rgb, steps: i32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(usize::try_from(steps).unwrap_or(0) * 4);
    let denom = f64::from((steps - 1).max(1));
    for i in 0..steps {
        let t = f64::from(i) / denom;
        let lerp = |a: u8, b: u8| -> u8 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to [0.0, 255.0]"
            )]
            let v = (f64::from(a) + (f64::from(b) - f64::from(a)) * t)
                .round()
                .clamp(0.0, 255.0) as u8;
            v
        };
        pixels.extend_from_slice(&[
            lerp(start.b, end.b),
            lerp(start.g, end.g),
            lerp(start.r, end.r),
            255,
        ]);
    }
    pixels
}
