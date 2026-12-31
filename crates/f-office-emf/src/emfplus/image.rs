//! EMF+ images (`EmfPlusImage`, MS-EMFPLUS 2.2.1.2) and their drawing by `DrawImagePoints`
//! (MS-EMFPLUS 2.3.4.9): a bitmap, of pixels or a compressed file, whose source rectangle lands
//! on the parallelogram of three points, and the EMF file of a metafile image.

use std::rc::Rc;

use f_office_paint::image_header::{bmp_pixels, gif_pixels, jpeg_header, png_header, tiff_pixels};
use f_office_paint::{FillRule, GroupClip, Image, ImageFormat, ImageItem, Item, Turn};

use crate::geometry::Point;
use crate::player::page_box;
use crate::{Clipped, Drawing, dib};

use super::draw::{EpFigure, closed_commands};
use super::read::{Cursor, EpRect};

/// The type of an image that holds a bitmap (MS-EMFPLUS 2.1.1.15 `ImageDataType`).
const IMAGE_BITMAP: u32 = 1;

/// The type of an image that holds a metafile (MS-EMFPLUS 2.1.1.15 `ImageDataType`).
const IMAGE_METAFILE: u32 = 2;

/// The types of a metafile that hold a placeable WMF or an EMF file: one with a placeable
/// header, one of GDI records, one of EMF+ records only, and one of both.
const METAFILE_WMF_PLACEABLE: u32 = 2;
const METAFILE_EMF: u32 = 3;
const METAFILE_EMF_PLUS_ONLY: u32 = 4;
const METAFILE_EMF_PLUS_DUAL: u32 = 5;

/// The length of a placeable WMF header, and the padded prefix written before the standard WMF
/// bytes inside an EMF+ metafile image object (22-byte header followed by a 2-byte zero pad).
const PLACEABLE_HEADER_BYTES: usize = 22;
const PLACEABLE_PREFIX_BYTES: usize = 24;

/// A bitmap of pixels, or of a compressed file (MS-EMFPLUS 2.1.1.2 `BitmapDataType`).
const BITMAP_PIXELS: u32 = 0;
const BITMAP_COMPRESSED: u32 = 1;

/// The pixel format of 32 bits of blue, green, red and a straight alpha (MS-EMFPLUS 2.1.1.25
/// `PixelFormat32bppARGB`).
const PIXEL_FORMAT_32_ARGB: u32 = 0x0026_200A;

/// The most pixels of a bitmap of pixels that the player reads.
const MAX_BITMAP_PIXELS: u64 = 1 << 26;

/// A bitmap of an `EmfPlusImage` object: its file and its size in pixels.
#[derive(Clone, Debug)]
pub(super) struct EpBitmap {
    /// The width and the height in pixels.
    pixels: (f64, f64),
    /// The file of the bitmap.
    image: Image,
}

/// The kind of metafile stored in [`EpMetafile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MetafileKind {
    /// An EMF, EMF+ only, or EMF+ dual file.
    Emf,
    /// A placeable WMF file (normalized to its 22-byte placeable header plus standard WMF bytes).
    WmfPlaceable,
}

/// The metafile bytes that an `EmfPlusImage` object holds.
#[derive(Clone, Debug)]
pub(super) struct EpMetafile {
    /// Whether the bytes are an EMF file or a placeable WMF file.
    pub(super) kind: MetafileKind,
    /// The bytes of the metafile.
    pub(super) file: Rc<[u8]>,
}

/// Parses an `EmfPlusImage` object that holds a metafile of type placeable WMF, EMF, EMF+ only,
/// or EMF+ dual; `None` for a bitmap, a non-placeable WMF, a malformed placeable prefix, and a
/// size past the object's data.
pub(super) fn parse_metafile(cursor: &mut Cursor<'_>) -> Option<EpMetafile> {
    let _version = cursor.u32()?;
    if cursor.u32()? != IMAGE_METAFILE {
        return None;
    }
    let kind = cursor.u32()?;
    let size = usize::try_from(cursor.u32()?).ok()?;
    match kind {
        METAFILE_EMF | METAFILE_EMF_PLUS_ONLY | METAFILE_EMF_PLUS_DUAL => Some(EpMetafile {
            kind: MetafileKind::Emf,
            file: cursor.take(size)?.into(),
        }),
        METAFILE_WMF_PLACEABLE => parse_placeable_wmf(cursor, size),
        _ => None,
    }
}

/// Reads a placeable WMF metafile image object: a 24-byte Aldus prefix (22-byte header followed
/// by a 2-byte zero pad) and `size` bytes of standard WMF records, normalized to the 22-byte
/// header followed by the WMF records.
fn parse_placeable_wmf(cursor: &mut Cursor<'_>, size: usize) -> Option<EpMetafile> {
    let prefix = cursor.take(PLACEABLE_PREFIX_BYTES)?;
    let key = u32::from_le_bytes(prefix.get(..4)?.try_into().ok()?);
    if key != crate::codes::META_PLACEABLE_KEY
        || prefix.get(PLACEABLE_HEADER_BYTES..PLACEABLE_PREFIX_BYTES)? != [0, 0]
    {
        return None;
    }
    let body = cursor.take(size)?;
    let mut normalized = Vec::with_capacity(PLACEABLE_HEADER_BYTES.checked_add(size)?);
    normalized.extend_from_slice(prefix.get(..PLACEABLE_HEADER_BYTES)?);
    normalized.extend_from_slice(body);
    Some(EpMetafile {
        kind: MetafileKind::WmfPlaceable,
        file: normalized.into(),
    })
}

/// Parses an `EmfPlusImage` object that holds a bitmap: a compressed file in a format that the
/// output crates decode, whose size its own header gives, or a bitmap of pixels of 32 bits with
/// a straight alpha, as rows from the top down. `None` for a metafile and for other bitmaps.
pub(super) fn parse_image(cursor: &mut Cursor<'_>) -> Option<EpBitmap> {
    let header = bitmap_header(cursor)?;
    let data = cursor.rest();
    let (image, pixels) = match (header.bitmap_type, header.pixel_format) {
        (BITMAP_COMPRESSED, _) => compressed_bitmap(data)?,
        (BITMAP_PIXELS, PIXEL_FORMAT_32_ARGB) => argb_bitmap(header.pixels, header.stride, data)?,
        _ => return None,
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a bitmap's size in pixels is far below 2^52"
    )]
    let pixels = (pixels.0 as f64, pixels.1 as f64);
    Some(EpBitmap { pixels, image })
}

/// The header of the bitmap of an `EmfPlusImage` object.
struct BitmapHeader {
    /// The width and the height in pixels.
    pixels: (i32, i32),
    /// The bytes of a row of pixels.
    stride: u32,
    pixel_format: u32,
    bitmap_type: u32,
}

/// Reads the header of an `EmfPlusImage` object that holds a bitmap; `None` for a metafile.
fn bitmap_header(cursor: &mut Cursor<'_>) -> Option<BitmapHeader> {
    let _version = cursor.u32()?;
    if cursor.u32()? != IMAGE_BITMAP {
        return None;
    }
    let width = i32::try_from(cursor.u32()?).ok()?;
    let height = i32::try_from(cursor.u32()?).ok()?;
    Some(BitmapHeader {
        pixels: (width, height),
        stride: cursor.u32()?,
        pixel_format: cursor.u32()?,
        bitmap_type: cursor.u32()?,
    })
}

/// The file of a compressed bitmap from `data` and its size in pixels, which its own header gives.
fn compressed_bitmap(data: &[u8]) -> Option<(Image, (u64, u64))> {
    let image = Image::new(data.to_vec());
    let pixels = file_pixels(image.format, data)?;
    Some((image, pixels))
}

/// A bitmap of `width` by `height` pixels of 32 bits with a straight alpha, as rows of `stride`
/// bytes from the top down in `data`, and its size in pixels. `None` for a bitmap of no pixel,
/// a stride that is not 4 bytes a pixel, more pixels than the limit or too few bytes.
fn argb_bitmap(
    (width, height): (i32, i32),
    stride: u32,
    data: &[u8],
) -> Option<(Image, (u64, u64))> {
    let row = u64::try_from(width).ok()?.checked_mul(4)?;
    let rows = u64::try_from(height).ok()?;
    if width == 0 || rows == 0 || u64::from(stride) != row {
        return None;
    }
    if row.checked_mul(rows)? / 4 > MAX_BITMAP_PIXELS {
        return None;
    }
    let bits = data.get(..usize::try_from(row * rows).ok()?)?;
    let image = Image::new(dib::with_alpha(width, -height, bits)?);
    Some((image, (u64::try_from(width).ok()?, rows)))
}

/// The size in pixels that the header of a compressed bitmap's file gives.
fn file_pixels(format: ImageFormat, data: &[u8]) -> Option<(u64, u64)> {
    let (width, height) = match format {
        ImageFormat::Png => png_header(data)?.pixels,
        ImageFormat::Jpeg => jpeg_header(data)?.pixels,
        ImageFormat::Gif => gif_pixels(data)?,
        ImageFormat::Bmp => bmp_pixels(data)?,
        ImageFormat::Tiff => tiff_pixels(data)?,
        _ => return None,
    };
    let size = (u64::try_from(width).ok()?, u64::try_from(height).ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// The drawings of `bitmap` of which the source rectangle `source`, in pixels from the bitmap's
/// top-left corner, lands on the parallelogram of the page whose top-left, top-right and
/// bottom-left corners are `corners`: the source takes whole pixels, which land on the
/// parallelogram or on a part of it where the source reaches past the bitmap
/// ([`source_pixels`]). It draws the whole bitmap where that map puts it, which shows inside
/// the parallelogram only when the pixels are not all of the bitmap's. `None` for a source that
/// takes no pixel or a place beyond the range of a length.
pub(super) fn image_drawings(
    bitmap: &EpBitmap,
    source: EpRect,
    corners: [Point; 3],
) -> Option<Vec<Drawing>> {
    let (source, corners) = source_pixels(source, bitmap.pixels, corners)?;
    let [top_left, top_right, bottom_left] = corners;
    let across = (top_right.x - top_left.x, top_right.y - top_left.y);
    let down = (bottom_left.x - top_left.x, bottom_left.y - top_left.y);
    let (width, height) = bitmap.pixels;
    let (at_x, at_y) = (-source.x / source.w, -source.y / source.h);
    let corner = Point::new(
        top_left.x + at_x * across.0 + at_y * down.0,
        top_left.y + at_x * across.1 + at_y * down.1,
    );
    let right = (across.0 * width / source.w, across.1 * width / source.w);
    let below = (down.0 * height / source.h, down.1 * height / source.h);
    // The pixels never pass the bitmap, so they are all of it when they start at its first pixel
    // and are as many as its own.
    let whole = source.x == 0.0 && source.y == 0.0 && source.w >= width && source.h >= height;
    let upright = right.1 == 0.0 && below.0 == 0.0 && right.0 > 0.0 && below.1 > 0.0;
    if upright {
        let clip = if whole {
            None
        } else {
            Some(page_box(top_left.x, top_left.y, across.0, down.1)?)
        };
        let place = page_box(corner.x, corner.y, right.0, below.1)?;
        return Some(vec![Drawing::Item(Item::Image(ImageItem {
            x: place.x,
            y: place.y,
            width: place.width,
            height: place.height,
            clip,
            turn: None,
            image: bitmap.image.clone(),
        }))]);
    }
    let item = turned_item(bitmap.image.clone(), corner, right, below)?;
    let drawing = Drawing::Item(Item::Image(item));
    if whole {
        return Some(vec![drawing]);
    }
    let figure = EpFigure {
        points: vec![
            top_left,
            top_right,
            Point::new(top_right.x + down.0, top_right.y + down.1),
            bottom_left,
        ],
        closed: true,
    };
    Some(vec![Drawing::Clipped(Clipped {
        clip: GroupClip {
            commands: closed_commands(&[figure])?,
            fill_rule: FillRule::NonZero,
        },
        drawings: vec![drawing],
    })])
}

/// The whole pixels that the source rectangle `source` of a bitmap of `width` by `height` pixels
/// takes, and the corners of the parallelogram `corners` on which they land. A source of the
/// whole bitmap, whose start plus half a pixel is 0 and whose length is the bitmap's size, each
/// cut to a whole number toward zero on both sides, takes the whole bitmap on the whole
/// parallelogram. Any other source is cut at the bitmap's edges on both sides, and each edge of
/// the parallelogram moves by the same share of it; a source inside the bitmap keeps its size.
/// The source's pixels, cut or not, then fit inside the bitmap ([`fitted`]) and land on the
/// parallelogram. `None` for a source of no size.
fn source_pixels(
    source: EpRect,
    (width, height): (f64, f64),
    corners: [Point; 3],
) -> Option<(EpRect, [Point; 3])> {
    if source.w <= 0.0 || source.h <= 0.0 {
        return None;
    }
    // Whether the source from `start` of `length` is the whole side of `count` pixels, and
    // whether it lies inside the side.
    let whole = |start: f64, length: f64, count: f64| {
        (start + 0.5).trunc() == 0.0 && length >= count && length < count + 1.0
    };
    let inside = |start: f64, length: f64, count: f64| start >= 0.0 && start + length <= count;
    let kept = (whole(source.x, source.w, width) && whole(source.y, source.h, height))
        || (inside(source.x, source.w, width) && inside(source.y, source.h, height));
    if kept {
        let across = fitted(source.x, source.w, width);
        let down = fitted(source.y, source.h, height);
        return Some((pixels_of(across, down)?, corners));
    }
    // The cut start and end of a side, and their shares of the source's length.
    let side = |start: f64, length: f64, count: f64| {
        let (first, last) = (start.max(0.0), (start + length).min(count));
        (
            first,
            last,
            (first - start) / length,
            (last - start) / length,
        )
    };
    let (left, right, from_x, to_x) = side(source.x, source.w, width);
    let (top, bottom, from_y, to_y) = side(source.y, source.h, height);
    let across = fitted(left, right - left, width);
    let down = fitted(top, bottom - top, height);
    let [top_left, top_right, bottom_left] = corners;
    let step_x = (top_right.x - top_left.x, top_right.y - top_left.y);
    let step_y = (bottom_left.x - top_left.x, bottom_left.y - top_left.y);
    let at = |x: f64, y: f64| {
        Point::new(
            top_left.x + x * step_x.0 + y * step_y.0,
            top_left.y + x * step_x.1 + y * step_y.1,
        )
    };
    Some((
        pixels_of(across, down)?,
        [at(from_x, from_y), at(to_x, from_y), at(from_x, to_y)],
    ))
}

/// The first pixel and the end of the whole pixels of a side of `count` pixels that a source
/// from `start` of `length` pixels takes: as many pixels as the length plus half a pixel, cut to
/// a whole number toward zero and at most `count`, from the start plus half a pixel, cut the
/// same way, moved back as far as they need to end at the side's last pixel and never before
/// its first.
fn fitted(start: f64, length: f64, count: f64) -> (f64, f64) {
    let length = (length + 0.5).trunc().min(count);
    let first = (start + 0.5).trunc().min(count - length).max(0.0);
    (first, first + length)
}

/// The rectangle of the pixels from `across` and `down`, each a first pixel and an end; `None`
/// when it holds no pixel.
fn pixels_of((left, right): (f64, f64), (top, bottom): (f64, f64)) -> Option<EpRect> {
    (right > left && bottom > top).then_some(EpRect {
        x: left,
        y: top,
        w: right - left,
        h: bottom - top,
    })
}

/// An image whose top-left corner lands on `corner` and whose steps of a whole width and a whole
/// height go `right` and `below`: an upright rectangle of their lengths about the same centre,
/// turned by the map of the two steps.
fn turned_item(
    image: Image,
    corner: Point,
    right: (f64, f64),
    below: (f64, f64),
) -> Option<ImageItem> {
    let width = right.0.hypot(right.1);
    let height = below.0.hypot(below.1);
    if width == 0.0 || height == 0.0 {
        return None;
    }
    let centre = Point::new(
        corner.x + f64::midpoint(right.0, below.0),
        corner.y + f64::midpoint(right.1, below.1),
    );
    let place = page_box(
        centre.x - width / 2.0,
        centre.y - height / 2.0,
        width,
        height,
    )?;
    let entry = |value: f64| {
        let scaled = (value * f64::from(Turn::SCALE)).round();
        (scaled.abs() <= f64::from(i32::MAX)).then(|| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the range is checked above"
            )]
            let whole = scaled as i32;
            whole
        })
    };
    Some(ImageItem {
        x: place.x,
        y: place.y,
        width: place.width,
        height: place.height,
        clip: None,
        turn: Some(Turn {
            xx: entry(right.0 / width)?,
            yx: entry(right.1 / width)?,
            xy: entry(below.0 / height)?,
            yy: entry(below.1 / height)?,
        }),
        image,
    })
}
