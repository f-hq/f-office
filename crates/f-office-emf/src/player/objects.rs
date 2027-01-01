//! The object table of the player: the objects that the records create, select and delete, at
//! the index that an EMF record names or at the lowest free place of a WMF file's table.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use f_office_paint::Rgb;

use super::{BLACK, MAX_OBJECTS, Player, WHITE};
use crate::character_set::CharacterSet;
use crate::command::{Brush, Font, Object, ObjectChange, Pen};
use crate::{RecordType, codes};

/// The free places of the object table of a WMF file, so that a create record finds the lowest
/// one without a scan of the table.
#[derive(Debug, Default)]
pub(super) struct FreePlaces {
    /// The places below `next` that a delete record freed, lowest first.
    freed: BinaryHeap<Reverse<u16>>,
    /// The lowest place that no object took yet, or 65,536 when every place was taken.
    next: u32,
}

impl FreePlaces {
    /// Takes the lowest free place, or gives `None` when the table is full.
    fn take(&mut self) -> Option<u16> {
        count_place_steps();
        if let Some(Reverse(place)) = self.freed.pop() {
            return Some(place);
        }
        let place = u16::try_from(self.next).ok()?;
        self.next += 1;
        Some(place)
    }

    /// Gives back a place whose object a record deleted.
    fn free(&mut self, place: u16) {
        self.freed.push(Reverse(place));
    }
}

#[cfg(test)]
thread_local! {
    /// The steps of the searches for a free place of the object table on this thread: one for
    /// each place that a search looks at. A test bounds the work of the object table by this
    /// count, and not by a time.
    pub(crate) static PLACE_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts a step of a search for a free place (`PLACE_STEPS`): [`FreePlaces::take`] looks at one
/// place, the lowest freed one or the lowest one that no object took. Only a test build keeps
/// the count.
fn count_place_steps() {
    #[cfg(test)]
    PLACE_STEPS.with(|steps| steps.set(steps.get() + 1));
}

impl Player {
    /// Does what a change of the object table asks of the player; `None` for a select of an
    /// object that does not exist, an object past [`MAX_OBJECTS`] or past a full WMF table, and
    /// a pattern brush, which is not drawn with.
    pub(super) fn apply_object(&mut self, record: RecordType, change: ObjectChange) -> Option<()> {
        match change {
            ObjectChange::Select(index) => self.select(index).then_some(()),
            ObjectChange::Create(index, object) => self.create(index, object).then_some(()),
            ObjectChange::CreateInFreePlace(object) => {
                self.create_in_free_place(object).then_some(())
            }
            ObjectChange::Delete(index) => {
                self.objects.remove(&index);
                Some(())
            }
            ObjectChange::PatternInFreePlace => self.pattern_in_free_place(record),
            // A WMF place becomes free when it held an object.
            ObjectChange::DeleteAndFree(place) => {
                if self.objects.remove(&u32::from(place)).is_some() {
                    self.places.free(place);
                }
                Some(())
            }
        }
    }

    /// Keeps `object` at `index`; `false`, with nothing kept, past [`MAX_OBJECTS`].
    fn create(&mut self, index: u32, object: Object) -> bool {
        let kept = self.objects.len() < MAX_OBJECTS || self.objects.contains_key(&index);
        if kept {
            self.objects.insert(index, object);
        }
        kept
    }

    /// `SelectObject`, with the stock objects of the high bit; `false`, with the state as
    /// it was, for an object that does not exist and a stock object other than the named pens
    /// and brushes.
    fn select(&mut self, index: u32) -> bool {
        if index & codes::STOCK_OBJECT != 0 {
            return self.select_stock(index);
        }
        match self.objects.get(&index).cloned() {
            Some(Object::Pen(pen)) => self.dc.pen = pen,
            Some(Object::Brush(brush)) => self.dc.brush = brush,
            Some(Object::Font(font)) => self.dc.font = Some(font),
            Some(Object::Other) => {}
            None => return false,
        }
        true
    }

    /// Selects the stock object `stock`, an index with the high bit; `false` for an unknown
    /// stock object.
    fn select_stock(&mut self, stock: u32) -> bool {
        let gray = |level: u8| {
            Some(Rgb {
                r: level,
                g: level,
                b: level,
            })
        };
        let brush = match stock {
            codes::WHITE_BRUSH | codes::DC_BRUSH => Some(Some(WHITE)),
            codes::LTGRAY_BRUSH => Some(gray(0xC0)),
            codes::GRAY_BRUSH => Some(gray(0x80)),
            codes::DKGRAY_BRUSH => Some(gray(0x40)),
            codes::BLACK_BRUSH => Some(Some(BLACK)),
            codes::NULL_BRUSH => Some(None),
            _ => None,
        };
        if let Some(color) = brush {
            self.dc.brush = Brush { color };
            return true;
        }
        let pen = match stock {
            codes::WHITE_PEN => Some(Some(WHITE)),
            codes::BLACK_PEN | codes::DC_PEN => Some(Some(BLACK)),
            codes::NULL_PEN => Some(None),
            _ => None,
        };
        if let Some(color) = pen {
            self.dc.pen = Pen::solid(color, None);
            return true;
        }
        if let Some(font) = stock_font(stock) {
            self.dc.font = Some(font);
            return true;
        }
        stock == codes::DEFAULT_PALETTE
    }

    /// Puts `object` at the lowest free place of a WMF file's object table; `false`, with
    /// nothing kept, when the table is full.
    fn create_in_free_place(&mut self, object: Object) -> bool {
        self.places
            .take()
            .is_some_and(|place| self.create(u32::from(place), object))
    }

    /// A pattern brush of a record of the type `record` at the lowest free place of a WMF
    /// file's object table: it keeps its place and is not drawn with, so it gives `None` and
    /// the record is left out; a full table warns once more.
    fn pattern_in_free_place(&mut self, record: RecordType) -> Option<()> {
        if !self.create_in_free_place(Object::Other) {
            self.skipped(record);
        }
        None
    }
}

/// Standard Windows GDI stock fonts (`StockObject` `0x8000_000A`..=`0x8000_0011`).
fn stock_font(stock: u32) -> Option<Font> {
    let (face, height, weight, pitch_and_family) = match stock {
        codes::SYSTEM_FONT | codes::DEVICE_DEFAULT_FONT => ("Arial", -16, 700, 0x22),
        codes::ANSI_VAR_FONT | codes::DEFAULT_GUI_FONT => ("Arial", -12, 400, 0x22),
        codes::OEM_FIXED_FONT | codes::ANSI_FIXED_FONT | codes::SYSTEM_FIXED_FONT => {
            ("Courier New", -12, 400, 0x31)
        }
        _ => return None,
    };
    Some(Font {
        face: face.to_owned(),
        height,
        width: 0,
        weight,
        italic: false,
        underline: false,
        strikeout: false,
        escapement: 0,
        charset: CharacterSet::of(codes::ANSI_CHARSET),
        charset_value: codes::ANSI_CHARSET,
        pitch_and_family,
    })
}
