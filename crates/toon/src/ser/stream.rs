use serde::Serialize;
use serde::ser::*;

#[cfg(feature = "json")]
use serde_json::Value;

use crate::encode::{primitives, writer::LineWriter};
use crate::options::Options;
#[cfg(not(feature = "json"))]
use crate::value::Value as IValue;

#[cfg(not(feature = "std"))]
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

#[cfg(feature = "std")]
use std::{format, string::String, vec::Vec};

pub fn to_string_streaming<T: Serialize>(value: &T, options: &Options) -> crate::Result<String> {
    let mut w = LineWriter::new();
    let mut ser = StreamingSerializer {
        w: &mut w,
        opts: options,
        indent: 0,
    };
    value
        .serialize(&mut ser)
        .map_err(|e| crate::error::Error::Message(e.to_string()))?;
    Ok(w.into_string())
}

#[derive(Debug)]
struct SerError {
    msg: String,
}

impl core::fmt::Display for SerError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.msg)
    }
}
impl serde::ser::Error for SerError {
    fn custom<T: core::fmt::Display>(t: T) -> Self {
        SerError {
            msg: format!("{}", t),
        }
    }
}

impl core::error::Error for SerError {}

struct StreamingSerializer<'a> {
    w: &'a mut LineWriter,
    opts: &'a Options,
    indent: usize,
}

impl StreamingSerializer<'_> {
    #[cfg(feature = "json")]
    fn write_root(&mut self, value: &BufferedValue) -> Result<(), SerError> {
        crate::encode::encoders::encode_value(value, self.w, self.opts, self.indent)
            .map_err(SerError::custom)
    }

    #[cfg(feature = "json")]
    fn write_field(&mut self, key: &str, value: &BufferedValue) -> Result<(), SerError> {
        crate::encode::encoders::encode_object_field(key, value, self.w, self.opts, self.indent)
            .map_err(SerError::custom)
    }

    #[cfg(not(feature = "json"))]
    fn write_root(&mut self, value: &BufferedValue) -> Result<(), SerError> {
        encode_root_alloc(value, self.w, self.opts, self.indent);
        Ok(())
    }

    #[cfg(not(feature = "json"))]
    fn write_field(&mut self, key: &str, value: &BufferedValue) -> Result<(), SerError> {
        let key = primitives::format_key(key);
        encode_field_alloc(&key, value, self.w, self.opts, self.indent, 1);
        Ok(())
    }
}

impl<'a, 'de> Serializer for &'a mut StreamingSerializer<'de> {
    type Ok = ();
    type Error = SerError;

    type SerializeSeq = SeqSer<'a, 'de>;
    type SerializeTuple = SeqSer<'a, 'de>;
    type SerializeTupleStruct = SeqSer<'a, 'de>;
    type SerializeTupleVariant = SeqSer<'a, 'de>;
    type SerializeMap = MapSer<'a, 'de>;
    type SerializeStruct = MapSer<'a, 'de>;
    type SerializeStructVariant = MapSer<'a, 'de>;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        self.w.line(self.indent, primitives::format_bool(v));
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        self.serialize_i64(v as i64)
    }
    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        self.serialize_i64(v as i64)
    }
    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        self.serialize_i64(v as i64)
    }
    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        self.w.line(self.indent, &v.to_string());
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        self.serialize_u64(v as u64)
    }
    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        self.serialize_u64(v as u64)
    }
    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        self.serialize_u64(v as u64)
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        self.w.line(self.indent, &v.to_string());
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.serialize_f64(v as f64)
    }
    fn serialize_f64(self, f: f64) -> Result<Self::Ok, Self::Error> {
        if f.is_finite() {
            self.w.line(self.indent, &primitives::format_f64(f));
        } else {
            self.w.line(self.indent, primitives::format_null());
        }
        Ok(())
    }
    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        self.w.line(
            self.indent,
            &primitives::format_string(&v.to_string(), self.opts.delimiter),
        );
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        self.w.line(
            self.indent,
            &primitives::format_string(v, self.opts.delimiter),
        );
        Ok(())
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        let mut seq = self.serialize_seq(Some(v.len()))?;
        for b in v {
            SerializeSeq::serialize_element(&mut seq, b)?;
        }
        SerializeSeq::end(seq)
    }
    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        self.w.line(self.indent, primitives::format_null());
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        self.w.line(self.indent, primitives::format_null());
        Ok(())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        self.serialize_unit()
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        self.serialize_str(variant)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.write_field(variant, &buffer_value(value, self.opts))
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(SeqSer {
            parent: self,
            variant: None,
            items: Vec::new(),
        })
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Ok(SeqSer {
            parent: self,
            variant: Some(variant),
            items: Vec::with_capacity(len),
        })
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(MapSer {
            parent: self,
            next_key: None,
            entry_count: 0,
            #[cfg(feature = "json")]
            buffered: None,
        })
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        self.serialize_map(None)
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        self.w
            .line_key_only(self.indent, &primitives::format_key(variant));
        self.indent += self.opts.indent;
        Ok(MapSer {
            parent: self,
            next_key: None,
            entry_count: 0,
            #[cfg(feature = "json")]
            buffered: None,
        })
    }
}

#[cfg(feature = "json")]
type BufferedValue = Value;
#[cfg(not(feature = "json"))]
type BufferedValue = IValue;

fn buffer_value<T: ?Sized + Serialize>(value: &T, opts: &Options) -> BufferedValue {
    #[cfg(feature = "json")]
    return crate::ser::value_builder::to_value(value, opts);
    #[cfg(not(feature = "json"))]
    return crate::ser::value_builder_alloc::to_value(value, opts);
}

/// Buffers a sequence, because its header needs the length and the kind of its items.
struct SeqSer<'a, 'de> {
    parent: &'a mut StreamingSerializer<'de>,
    /// The name of the tuple variant that the items belong to
    variant: Option<&'static str>,
    items: Vec<BufferedValue>,
}

impl<'a, 'de> SerializeSeq for SeqSer<'a, 'de> {
    type Ok = ();
    type Error = SerError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(buffer_value(value, self.parent.opts));
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let items = BufferedValue::Array(self.items);
        match self.variant {
            Some(variant) => self.parent.write_field(variant, &items),
            None => self.parent.write_root(&items),
        }
    }
}

impl<'a, 'de> SerializeTuple for SeqSer<'a, 'de> {
    type Ok = ();
    type Error = SerError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        SerializeSeq::end(self)
    }
}

impl<'a, 'de> SerializeTupleStruct for SeqSer<'a, 'de> {
    type Ok = ();
    type Error = SerError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        SerializeSeq::end(self)
    }
}

impl<'a, 'de> SerializeTupleVariant for SeqSer<'a, 'de> {
    type Ok = ();
    type Error = SerError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        SerializeSeq::end(self)
    }
}

struct MapSer<'a, 'de> {
    parent: &'a mut StreamingSerializer<'de>,
    next_key: Option<String>,
    entry_count: usize,
    /// Buffered entries for key folding collision detection
    #[cfg(feature = "json")]
    buffered: Option<Vec<(String, Value)>>,
}

impl<'a, 'de> SerializeMap for MapSer<'a, 'de> {
    type Ok = ();
    type Error = SerError;

    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        let s = key_to_string(key, self.parent.opts)?;
        self.next_key = Some(s);
        Ok(())
    }

    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        let key = self.next_key.take().unwrap_or_default();

        // When key folding is enabled, buffer entries for collision detection
        #[cfg(feature = "json")]
        if self.parent.opts.key_folding == crate::options::KeyFolding::Safe {
            let val = crate::ser::value_builder::to_value(value, self.parent.opts);
            if self.buffered.is_none() {
                self.buffered = Some(Vec::new());
            }
            self.buffered.as_mut().unwrap().push((key, val));
            self.entry_count += 1;
            return Ok(());
        }

        let key_fmt = primitives::format_key(&key);

        // Try scalar first
        if let Ok(sv) = try_scalar_to_string(value, self.parent.opts) {
            self.parent.w.line_kv(self.parent.indent, &key_fmt, &sv);
            self.entry_count += 1;
            return Ok(());
        }

        let value = buffer_value(value, self.parent.opts);
        self.parent.write_field(&key, &value)?;
        self.entry_count += 1;
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        // Emit buffered entries with collision detection
        #[cfg(feature = "json")]
        if let Some(entries) = self.buffered {
            // Collect all keys for collision detection
            let sibling_keys: Vec<String> = entries.iter().map(|(k, _)| k.clone()).collect();

            for (key, val) in entries {
                crate::encode::encoders::encode_object_field_with_siblings(
                    &key,
                    &val,
                    self.parent.w,
                    self.parent.opts,
                    self.parent.indent,
                    &sibling_keys,
                )
                .map_err(|e| SerError::custom(e.to_string()))?;
            }
        }
        Ok(())
    }
}

impl<'a, 'de> SerializeStruct for MapSer<'a, 'de> {
    type Ok = ();
    type Error = SerError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        SerializeMap::serialize_key(self, &key)?;
        SerializeMap::serialize_value(self, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        SerializeMap::end(self)
    }
}

impl<'a, 'de> SerializeStructVariant for MapSer<'a, 'de> {
    type Ok = ();
    type Error = SerError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        SerializeStruct::serialize_field(self, key, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        SerializeStruct::end(self)
    }
}

#[cfg(not(feature = "json"))]
fn format_primitive_alloc(v: &IValue, opts: &Options) -> String {
    match v {
        IValue::Bool(b) => primitives::format_bool(*b).to_string(),
        IValue::Number(n) => n.to_string(),
        IValue::String(s) => primitives::format_string(s, opts.delimiter),
        _ => primitives::format_null().to_string(),
    }
}

#[cfg(not(feature = "json"))]
fn join_primitives_alloc<'v>(values: impl Iterator<Item = &'v IValue>, opts: &Options) -> String {
    let cells: Vec<String> = values.map(|v| format_primitive_alloc(v, opts)).collect();
    cells.join(&primitives::delimiter_char(opts.delimiter).to_string())
}

/// The columns, if `items` are objects with the same keys and only primitive values.
#[cfg(not(feature = "json"))]
fn table_columns_alloc(items: &[IValue]) -> Option<Vec<&str>> {
    let IValue::Object(first) = items.first()? else {
        return None;
    };
    let columns: Vec<&str> = first.iter().map(|(k, _)| k.as_str()).collect();
    let fits = |item: &IValue| match item {
        IValue::Object(fields) => {
            fields.len() == columns.len()
                && fields.iter().all(|(_, v)| v.is_primitive())
                && columns.iter().all(|c| fields.iter().any(|(k, _)| k == c))
        }
        _ => false,
    };
    (!columns.is_empty() && items.iter().all(fits)).then_some(columns)
}

#[cfg(not(feature = "json"))]
fn encode_root_alloc(v: &IValue, w: &mut LineWriter, opts: &Options, indent: usize) {
    match v {
        IValue::Array(items) => encode_array_alloc("", items, w, opts, indent, 1),
        IValue::Object(fields) => encode_fields_alloc(fields, w, opts, indent),
        _ => w.line(indent, &format_primitive_alloc(v, opts)),
    }
}

#[cfg(not(feature = "json"))]
fn encode_fields_alloc(
    fields: &[(String, IValue)],
    w: &mut LineWriter,
    opts: &Options,
    indent: usize,
) {
    for (key, value) in fields {
        encode_field_alloc(&primitives::format_key(key), value, w, opts, indent, 1);
    }
}

/// Writes `lead` and `value`, with what is nested in it `depth` levels deeper.
#[cfg(not(feature = "json"))]
fn encode_field_alloc(
    lead: &str,
    value: &IValue,
    w: &mut LineWriter,
    opts: &Options,
    indent: usize,
    depth: usize,
) {
    match value {
        IValue::Array(items) => encode_array_alloc(lead, items, w, opts, indent, depth),
        IValue::Object(fields) => {
            w.line_key_only(indent, lead);
            encode_fields_alloc(fields, w, opts, indent + depth * opts.indent);
        }
        _ => w.line_kv(indent, lead, &format_primitive_alloc(value, opts)),
    }
}

/// Writes `lead`, the array header and the items, those on their own lines `depth` levels deeper.
#[cfg(not(feature = "json"))]
fn encode_array_alloc(
    lead: &str,
    items: &[IValue],
    w: &mut LineWriter,
    opts: &Options,
    indent: usize,
    depth: usize,
) {
    let child_indent = indent + depth * opts.indent;
    let length = primitives::format_bracket_segment(items.len(), opts.delimiter);
    if let Some(columns) = table_columns_alloc(items) {
        let names: Vec<String> = columns.iter().map(|c| primitives::format_key(c)).collect();
        let names = primitives::format_fields_segment(&names, opts.delimiter);
        w.line(indent, &format!("{lead}{length}{names}:"));
        for item in items {
            let IValue::Object(fields) = item else {
                continue;
            };
            let cells = columns
                .iter()
                .filter_map(|c| fields.iter().find(|(k, _)| k == c).map(|(_, v)| v));
            w.line(child_indent, &join_primitives_alloc(cells, opts));
        }
    } else if !items.is_empty() && items.iter().all(IValue::is_primitive) {
        let values = join_primitives_alloc(items.iter(), opts);
        w.line_kv(indent, &format!("{lead}{length}"), &values);
    } else {
        w.line_key_only(indent, &format!("{lead}{length}"));
        for item in items {
            encode_list_item_alloc(item, w, opts, child_indent);
        }
    }
}

#[cfg(not(feature = "json"))]
fn encode_list_item_alloc(item: &IValue, w: &mut LineWriter, opts: &Options, indent: usize) {
    match item {
        IValue::Array(items) => encode_array_alloc("- ", items, w, opts, indent, 1),
        IValue::Object(fields) => match fields.split_first() {
            Some(((key, value), rest)) => {
                let lead = format!("- {}", primitives::format_key(key));
                encode_field_alloc(&lead, value, w, opts, indent, 2);
                encode_fields_alloc(rest, w, opts, indent + opts.indent);
            }
            None => w.line(indent, "-"),
        },
        _ => w.line_list_item(indent, &format_primitive_alloc(item, opts)),
    }
}

fn try_scalar_to_string<T: ?Sized + Serialize>(
    value: &T,
    opts: &Options,
) -> Result<String, SerError> {
    let mut s = ScalarSerializer { out: None, opts };
    match value.serialize(&mut s) {
        Ok(()) => s.out.ok_or_else(|| SerError::custom("no scalar")),
        Err(e) => Err(e),
    }
}

struct ScalarSerializer<'a> {
    out: Option<String>,
    opts: &'a Options,
}

impl<'a, 'de> Serializer for &'a mut ScalarSerializer<'de> {
    type Ok = ();
    type Error = SerError;
    type SerializeSeq = Impossible<(), SerError>;
    type SerializeTuple = Impossible<(), SerError>;
    type SerializeTupleStruct = Impossible<(), SerError>;
    type SerializeTupleVariant = Impossible<(), SerError>;
    type SerializeMap = Impossible<(), SerError>;
    type SerializeStruct = Impossible<(), SerError>;
    type SerializeStructVariant = Impossible<(), SerError>;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        self.out = Some(primitives::format_bool(v).to_string());
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.serialize_f64(v as f64)
    }
    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        if v.is_finite() {
            self.out = Some(primitives::format_f64(v));
        } else if v.is_nan() {
            self.out = Some(primitives::escape_and_quote("NaN"));
        } else if v.is_sign_positive() {
            self.out = Some(primitives::escape_and_quote("Infinity"));
        } else {
            self.out = Some(primitives::escape_and_quote("-Infinity"));
        }
        Ok(())
    }
    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        self.out = Some(primitives::format_string(
            &v.to_string(),
            self.opts.delimiter,
        ));
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        self.out = Some(primitives::format_string(v, self.opts.delimiter));
        Ok(())
    }
    fn serialize_bytes(self, _v: &[u8]) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        self.out = Some(primitives::format_null().to_string());
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, _value: &T) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        self.out = Some(primitives::format_null().to_string());
        Ok(())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        self.serialize_unit()
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        self.serialize_str(variant)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(SerError::custom("non-scalar"))
    }
}

fn key_to_string<T: ?Sized + Serialize>(key: &T, _opts: &Options) -> Result<String, SerError> {
    let mut s = KeySerializer { out: None };
    key.serialize(&mut s)?;
    s.out.ok_or_else(|| SerError::custom("invalid key"))
}

struct KeySerializer {
    out: Option<String>,
}

impl Serializer for &mut KeySerializer {
    type Ok = ();
    type Error = SerError;
    type SerializeSeq = Impossible<(), SerError>;
    type SerializeTuple = Impossible<(), SerError>;
    type SerializeTupleStruct = Impossible<(), SerError>;
    type SerializeTupleVariant = Impossible<(), SerError>;
    type SerializeMap = Impossible<(), SerError>;
    type SerializeStruct = Impossible<(), SerError>;
    type SerializeStructVariant = Impossible<(), SerError>;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        self.out = Some(if v { "true".into() } else { "false".into() });
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.out = Some(primitives::format_f64(v as f64));
        Ok(())
    }
    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        self.out = Some(primitives::format_f64(v));
        Ok(())
    }
    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        self.out = Some(v.to_string());
        Ok(())
    }
    fn serialize_bytes(self, _v: &[u8]) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        self.out = Some("null".into());
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, _value: &T) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        self.out = Some("null".into());
        Ok(())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        self.serialize_unit()
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        self.serialize_str(variant)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(SerError::custom("invalid key"))
    }
}
