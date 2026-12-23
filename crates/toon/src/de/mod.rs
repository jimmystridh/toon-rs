//! serde::Deserializer implementation backed by internal Value (alloc-friendly)

#[cfg(not(feature = "std"))]
use alloc::{format, string::String, vec::Vec};

#[cfg(all(feature = "de_direct", feature = "json"))]
use core::any::TypeId;

use serde::de::{self, DeserializeOwned, IntoDeserializer, MapAccess, SeqAccess};

use crate::value::{Number, Value};
use crate::{Result, options::Options};

#[cfg(feature = "de_direct")]
pub mod direct;

#[cfg(all(feature = "de_direct", feature = "json"))]
use serde_json::Value as JsonValue;

#[derive(Debug)]
pub struct DeError {
    msg: String,
}

impl core::fmt::Display for DeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.msg)
    }
}
impl de::Error for DeError {
    fn custom<T: core::fmt::Display>(t: T) -> Self {
        DeError {
            msg: format!("{}", t),
        }
    }
}
impl core::error::Error for DeError {}

pub struct Deserializer {
    value: Value,
}

impl Deserializer {
    pub fn from_value(value: Value) -> Self {
        Self { value }
    }
}

impl<'de> de::Deserializer<'de> for Deserializer {
    type Error = DeError;

    fn deserialize_any<V>(self, visitor: V) -> core::result::Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        match self.value {
            Value::Null => visitor.visit_unit(),
            Value::Bool(b) => visitor.visit_bool(b),
            Value::Number(n) => match n {
                Number::I64(i) => visitor.visit_i64(i),
                Number::U64(u) => visitor.visit_u64(u),
                Number::F64(f) => visitor.visit_f64(f),
            },
            Value::String(s) => visitor.visit_string(s),
            Value::Array(arr) => {
                struct SA {
                    elems: Vec<Value>,
                    idx: usize,
                }
                impl<'de> SeqAccess<'de> for SA {
                    type Error = DeError;
                    fn next_element_seed<T>(
                        &mut self,
                        seed: T,
                    ) -> core::result::Result<Option<T::Value>, Self::Error>
                    where
                        T: de::DeserializeSeed<'de>,
                    {
                        if self.idx >= self.elems.len() {
                            return Ok(None);
                        }
                        let v = core::mem::replace(&mut self.elems[self.idx], Value::Null);
                        self.idx += 1;
                        let de = Deserializer { value: v };
                        seed.deserialize(de).map(Some)
                    }
                }
                visitor.visit_seq(SA { elems: arr, idx: 0 })
            }
            Value::Object(obj) => {
                struct MA {
                    entries: Vec<(String, Value)>,
                    idx: usize,
                    next_val: Option<Value>,
                }
                impl<'de> MapAccess<'de> for MA {
                    type Error = DeError;
                    fn next_key_seed<K>(
                        &mut self,
                        seed: K,
                    ) -> core::result::Result<Option<K::Value>, Self::Error>
                    where
                        K: de::DeserializeSeed<'de>,
                    {
                        if self.idx >= self.entries.len() {
                            return Ok(None);
                        }
                        let (ref key, ref val) = self.entries[self.idx];
                        let de_key = key.clone().into_deserializer();
                        self.next_val = Some(val.clone());
                        seed.deserialize(de_key).map(Some)
                    }
                    fn next_value_seed<VV>(
                        &mut self,
                        seed: VV,
                    ) -> core::result::Result<VV::Value, Self::Error>
                    where
                        VV: de::DeserializeSeed<'de>,
                    {
                        let v = self.next_val.take().unwrap_or(Value::Null);
                        self.idx += 1;
                        let de = Deserializer { value: v };
                        seed.deserialize(de)
                    }
                }
                visitor.visit_map(MA {
                    entries: obj,
                    idx: 0,
                    next_val: None,
                })
            }
        }
    }

    fn deserialize_option<V>(self, visitor: V) -> core::result::Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        match self.value {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> core::result::Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> core::result::Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        let (variant, content) = match self.value {
            Value::String(variant) => (variant, Value::Null),
            Value::Object(mut fields) if fields.len() == 1 => fields.remove(0),
            _ => {
                return Err(de::Error::custom(
                    "expected an enum: a variant name or an object with one key",
                ));
            }
        };
        visitor.visit_enum(EnumDe { variant, content })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf
        unit unit_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

struct EnumDe {
    variant: String,
    content: Value,
}

impl<'de> de::EnumAccess<'de> for EnumDe {
    type Error = DeError;
    type Variant = Deserializer;

    fn variant_seed<V>(
        self,
        seed: V,
    ) -> core::result::Result<(V::Value, Self::Variant), Self::Error>
    where
        V: de::DeserializeSeed<'de>,
    {
        let name: de::value::StringDeserializer<DeError> = self.variant.into_deserializer();
        Ok((
            seed.deserialize(name)?,
            Deserializer::from_value(self.content),
        ))
    }
}

impl<'de> de::VariantAccess<'de> for Deserializer {
    type Error = DeError;

    fn unit_variant(self) -> core::result::Result<(), Self::Error> {
        de::Deserialize::deserialize(self)
    }

    fn newtype_variant_seed<T>(self, seed: T) -> core::result::Result<T::Value, Self::Error>
    where
        T: de::DeserializeSeed<'de>,
    {
        seed.deserialize(self)
    }

    fn tuple_variant<V>(
        self,
        _len: usize,
        visitor: V,
    ) -> core::result::Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        de::Deserializer::deserialize_any(self, visitor)
    }

    fn struct_variant<V>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> core::result::Result<V::Value, Self::Error>
    where
        V: de::Visitor<'de>,
    {
        de::Deserializer::deserialize_any(self, visitor)
    }
}

pub fn from_str<T: DeserializeOwned + 'static>(s: &str, options: &Options) -> Result<T> {
    #[cfg(feature = "de_direct")]
    {
        #[cfg(feature = "json")]
        {
            if TypeId::of::<T>() == TypeId::of::<JsonValue>() {
                return from_str_via_internal_value(s, options);
            }
        }
        crate::de::direct::from_str(s, options)
    }

    #[cfg(not(feature = "de_direct"))]
    {
        from_str_via_internal_value(s, options)
    }
}

#[cfg_attr(all(feature = "de_direct", not(feature = "json")), allow(dead_code))]
fn from_str_via_internal_value<T: DeserializeOwned>(s: &str, options: &Options) -> Result<T> {
    let lines = crate::decode::scanner::scan(s);
    if options.strict {
        // Collect raw lines for tab detection
        let raw_lines: Vec<&str> = s.lines().collect();
        if let Err(e) = crate::decode::validation::validate_indentation_with_size(
            &lines,
            &raw_lines,
            options.indent,
        ) {
            return Err(crate::error::Error::Syntax {
                line: e.line,
                message: e.message,
            });
        }
    }
    let mut v = crate::decode::parser::parse_with_options(lines, options)?;

    // Apply path expansion if enabled
    if options.expand_paths == crate::options::ExpandPaths::Safe {
        v = crate::decode::path_expand::expand_paths(v, options.strict)
            .map_err(crate::error::Error::Message)?;
    }

    let deser = Deserializer::from_value(v);
    let t = T::deserialize(deser).map_err(|e: DeError| crate::error::Error::Message(e.msg))?;
    Ok(t)
}
