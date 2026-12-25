//! Numbers that tell whether a score, or a part of it, is still the same.
//!
//! The model has no comparison of its own, but everything in it can be written out. Here it is
//! written into a hash instead of a file.

use serde::ser::{
    Serialize, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant, Serializer,
};
use std::fmt::Display;

/// A number for `value` that is another one when anything in it changes.
pub(crate) fn fingerprint(value: &impl Serialize) -> u64 {
    let mut print = Print::default();
    let _ = value.serialize(&mut print);
    print.hash
}

/// A score taken apart: a number for every bar, staff by staff, and one for all the rest that has
/// a part in how a page looks.
pub(crate) fn score_fingerprint(score: &ruscore_core::Score) -> (Vec<u64>, u64) {
    let mut print = Print { bars: Some(Vec::new()), ..Default::default() };
    let _ = score.serialize(&mut print);
    (print.bars.unwrap_or_default(), print.hash)
}

/// One number for two.
pub(crate) fn mix(a: u64, b: u64) -> u64 {
    let mixed = (a ^ b).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed ^ mixed >> 29
}

#[derive(Default)]
struct Print {
    hash: u64,
    /// Bars are kept apart when there is a list for them.
    bars: Option<Vec<u64>>,
    /// The next list is one of bars.
    bars_next: bool,
}

impl Print {
    fn add(&mut self, value: u64) {
        self.hash = mix(self.hash.rotate_left(5), value.wrapping_add(1));
    }

    fn add_bytes(&mut self, bytes: &[u8]) {
        self.add(bytes.len() as u64);
        for chunk in bytes.chunks(8) {
            let mut eight = [0; 8];
            eight[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(eight));
        }
    }
}

/// Never happens: a hash can take in everything.
#[derive(Debug)]
struct Failed;

impl Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("the score cannot be read")
    }
}

impl std::error::Error for Failed {}

impl serde::ser::Error for Failed {
    fn custom<T: Display>(_: T) -> Self {
        Self
    }
}

type Done = Result<(), Failed>;

/// The inside of a list or structure.
struct Inside<'a> {
    print: &'a mut Print,
    /// Its members are bars.
    bars: bool,
}

/// Parts of a score that are looked at by themselves, or do not show on the page's lines.
fn is_apart(structure: &str, field: &str) -> bool {
    match structure {
        "Score" => matches!(field, "metadata" | "spanners"),
        "Part" => field.starts_with("midi_"),
        _ => false,
    }
}

impl<'a> Serializer for &'a mut Print {
    type Ok = ();
    type Error = Failed;
    type SerializeSeq = Inside<'a>;
    type SerializeTuple = Inside<'a>;
    type SerializeTupleStruct = Inside<'a>;
    type SerializeTupleVariant = Inside<'a>;
    type SerializeMap = Inside<'a>;
    type SerializeStruct = Fields<'a>;
    type SerializeStructVariant = Fields<'a>;

    fn serialize_bool(self, v: bool) -> Done {
        self.add(u64::from(v));
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> Done {
        self.serialize_i64(v.into())
    }
    fn serialize_i16(self, v: i16) -> Done {
        self.serialize_i64(v.into())
    }
    fn serialize_i32(self, v: i32) -> Done {
        self.serialize_i64(v.into())
    }
    fn serialize_i64(self, v: i64) -> Done {
        self.add(v as u64);
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Done {
        self.serialize_u64(v.into())
    }
    fn serialize_u16(self, v: u16) -> Done {
        self.serialize_u64(v.into())
    }
    fn serialize_u32(self, v: u32) -> Done {
        self.serialize_u64(v.into())
    }
    fn serialize_u64(self, v: u64) -> Done {
        self.add(v);
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Done {
        self.serialize_u64(v.to_bits().into())
    }
    fn serialize_f64(self, v: f64) -> Done {
        self.serialize_u64(v.to_bits())
    }
    fn serialize_char(self, v: char) -> Done {
        self.serialize_u64(v.into())
    }
    fn serialize_str(self, v: &str) -> Done {
        self.serialize_bytes(v.as_bytes())
    }
    fn serialize_bytes(self, v: &[u8]) -> Done {
        self.add_bytes(v);
        Ok(())
    }
    fn serialize_none(self) -> Done {
        self.serialize_u64(0)
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Done {
        self.add(1);
        value.serialize(self)
    }
    fn serialize_unit(self) -> Done {
        self.serialize_u64(2)
    }
    fn serialize_unit_struct(self, _: &'static str) -> Done {
        self.serialize_unit()
    }
    fn serialize_unit_variant(self, _: &'static str, index: u32, _: &'static str) -> Done {
        self.serialize_u32(index)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _: &'static str, value: &T) -> Done {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(self, _: &'static str, index: u32, _: &'static str, value: &T) -> Done {
        self.add(index.into());
        value.serialize(self)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Inside<'a>, Failed> {
        self.add(3);
        let bars = std::mem::take(&mut self.bars_next);
        Ok(Inside { print: self, bars })
    }
    fn serialize_tuple(self, length: usize) -> Result<Inside<'a>, Failed> {
        self.serialize_seq(Some(length))
    }
    fn serialize_tuple_struct(self, _: &'static str, length: usize) -> Result<Inside<'a>, Failed> {
        self.serialize_seq(Some(length))
    }
    fn serialize_tuple_variant(self, _: &'static str, index: u32, _: &'static str, length: usize) -> Result<Inside<'a>, Failed> {
        self.add(index.into());
        self.serialize_seq(Some(length))
    }
    fn serialize_map(self, length: Option<usize>) -> Result<Inside<'a>, Failed> {
        self.serialize_seq(length)
    }
    fn serialize_struct(self, name: &'static str, _: usize) -> Result<Fields<'a>, Failed> {
        Ok(Fields { print: self, of: name, number: 0 })
    }
    fn serialize_struct_variant(self, name: &'static str, index: u32, _: &'static str, _: usize) -> Result<Fields<'a>, Failed> {
        self.add(index.into());
        Ok(Fields { print: self, of: name, number: 0 })
    }
}

impl Inside<'_> {
    fn member<T: ?Sized + Serialize>(&mut self, value: &T) -> Done {
        if self.bars {
            let around = std::mem::take(&mut self.print.hash);
            value.serialize(&mut *self.print)?;
            let bar = std::mem::replace(&mut self.print.hash, around);
            self.print.bars.get_or_insert_default().push(bar);
            return Ok(());
        }
        self.print.add(4); // So that lists of lists do not run together.
        value.serialize(&mut *self.print)
    }

    fn close(self) -> Done {
        self.print.add(5);
        Ok(())
    }
}

impl SerializeSeq for Inside<'_> {
    type Ok = ();
    type Error = Failed;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Done {
        self.member(value)
    }
    fn end(self) -> Done {
        self.close()
    }
}

impl SerializeTuple for Inside<'_> {
    type Ok = ();
    type Error = Failed;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Done {
        self.member(value)
    }
    fn end(self) -> Done {
        self.close()
    }
}

impl SerializeTupleStruct for Inside<'_> {
    type Ok = ();
    type Error = Failed;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Done {
        self.member(value)
    }
    fn end(self) -> Done {
        self.close()
    }
}

impl SerializeTupleVariant for Inside<'_> {
    type Ok = ();
    type Error = Failed;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Done {
        self.member(value)
    }
    fn end(self) -> Done {
        self.close()
    }
}

impl SerializeMap for Inside<'_> {
    type Ok = ();
    type Error = Failed;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Done {
        self.member(key)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Done {
        self.member(value)
    }
    fn end(self) -> Done {
        self.close()
    }
}

/// The inside of a structure with names. Fields at their default may be left out, so each goes
/// in with its number.
struct Fields<'a> {
    print: &'a mut Print,
    of: &'static str,
    number: u64,
}

impl SerializeStruct for Fields<'_> {
    type Ok = ();
    type Error = Failed;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, name: &'static str, value: &T) -> Done {
        self.number += 1;
        if self.print.bars.is_some() {
            if is_apart(self.of, name) {
                return Ok(());
            }
            self.print.bars_next = (self.of, name) == ("Staff", "measures");
        }
        self.print.add(self.number);
        value.serialize(&mut *self.print)
    }
    fn skip_field(&mut self, _: &'static str) -> Done {
        self.number += 1;
        Ok(())
    }
    fn end(self) -> Done {
        self.print.add(6);
        Ok(())
    }
}

impl SerializeStructVariant for Fields<'_> {
    type Ok = ();
    type Error = Failed;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, name: &'static str, value: &T) -> Done {
        SerializeStruct::serialize_field(self, name, value)
    }
    fn end(self) -> Done {
        SerializeStruct::end(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruscore_core::{Duration, Note, Pitch, Score, Step};

    #[test]
    fn a_change_in_a_bar_changes_only_its_number() {
        let mut score = Score::default();
        let part = score.parts.first_mut().expect("a new score has a part");
        part.staves[0].measures.resize_with(3, Default::default);
        let before = score_fingerprint(&score);
        assert_eq!(before, score_fingerprint(&score.clone()));
        let note = Note::new(Pitch::new(Step::C, 4), Duration::Quarter);
        score.parts[0].staves[0].measures[1].voices[0].push(note);
        let after = score_fingerprint(&score);
        assert_eq!((before.0[0], before.0[2], before.1), (after.0[0], after.0[2], after.1));
        assert_ne!(before.0[1], after.0[1]);
        score.settings.key_signature.fifths = 2;
        assert_ne!(after.1, score_fingerprint(&score).1);
    }
}
