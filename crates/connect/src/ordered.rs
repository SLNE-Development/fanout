//! A JSON value that keeps object keys in file order, so rewriting someone else's config file only
//! changes what we meant to change (serde_json's `Value` sorts keys without `preserve_order`, and that
//! feature would leak into every crate of the workspace).

use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, PartialEq)]
pub enum OValue {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<OValue>),
    Object(Vec<(String, OValue)>),
}

impl OValue {
    pub fn object() -> OValue {
        OValue::Object(Vec::new())
    }

    pub fn get(&self, key: &str) -> Option<&OValue> {
        match self {
            OValue::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Sets `key` (replacing in place, or appending). No-op for non-objects.
    pub fn set(&mut self, key: &str, value: OValue) {
        if let OValue::Object(entries) = self {
            match entries.iter_mut().find(|(k, _)| k == key) {
                Some((_, v)) => *v = value,
                None => entries.push((key.to_owned(), value)),
            }
        }
    }

    /// The object at `key`, created (or replaced, if it is not an object) when needed.
    pub fn object_mut(&mut self, key: &str) -> Option<&mut OValue> {
        let OValue::Object(entries) = self else {
            return None;
        };
        let idx = match entries.iter().position(|(k, _)| k == key) {
            Some(i) => {
                if !matches!(entries[i].1, OValue::Object(_)) {
                    entries[i].1 = OValue::object();
                }
                i
            }
            None => {
                entries.push((key.to_owned(), OValue::object()));
                entries.len() - 1
            }
        };
        Some(&mut entries[idx].1)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            OValue::String(s) => Some(s),
            _ => None,
        }
    }
}

impl From<serde_json::Value> for OValue {
    fn from(v: serde_json::Value) -> Self {
        match v {
            serde_json::Value::Null => OValue::Null,
            serde_json::Value::Bool(b) => OValue::Bool(b),
            serde_json::Value::Number(n) => OValue::Number(n),
            serde_json::Value::String(s) => OValue::String(s),
            serde_json::Value::Array(a) => OValue::Array(a.into_iter().map(OValue::from).collect()),
            serde_json::Value::Object(m) => {
                OValue::Object(m.into_iter().map(|(k, v)| (k, OValue::from(v))).collect())
            }
        }
    }
}

impl Serialize for OValue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            OValue::Null => s.serialize_unit(),
            OValue::Bool(b) => s.serialize_bool(*b),
            OValue::Number(n) => n.serialize(s),
            OValue::String(v) => s.serialize_str(v),
            OValue::Array(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for i in items {
                    seq.serialize_element(i)?;
                }
                seq.end()
            }
            OValue::Object(entries) => {
                let mut map = s.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

struct OVisitor;

impl<'de> Visitor<'de> for OVisitor {
    type Value = OValue;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any JSON value")
    }
    fn visit_unit<E>(self) -> Result<OValue, E> {
        Ok(OValue::Null)
    }
    fn visit_none<E>(self) -> Result<OValue, E> {
        Ok(OValue::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<OValue, E> {
        Ok(OValue::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<OValue, E> {
        Ok(OValue::Number(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<OValue, E> {
        Ok(OValue::Number(v.into()))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<OValue, E> {
        serde_json::Number::from_f64(v)
            .map(OValue::Number)
            .ok_or_else(|| E::custom("invalid number"))
    }
    fn visit_str<E>(self, v: &str) -> Result<OValue, E> {
        Ok(OValue::String(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<OValue, E> {
        Ok(OValue::String(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<OValue, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = seq.next_element()? {
            out.push(v);
        }
        Ok(OValue::Array(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<OValue, A::Error> {
        let mut out: Vec<(String, OValue)> = Vec::new();
        while let Some((k, v)) = map.next_entry::<String, OValue>()? {
            // Duplicate keys: last one wins, like serde_json.
            match out.iter_mut().find(|(ek, _)| *ek == k) {
                Some((_, ev)) => *ev = v,
                None => out.push((k, v)),
            }
        }
        Ok(OValue::Object(out))
    }
}

impl<'de> Deserialize<'de> for OValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<OValue, D::Error> {
        d.deserialize_any(OVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_key_order() {
        let raw = r#"{"z":1,"a":{"y":true,"b":[1,2.5,"x",null]}}"#;
        let v: OValue = serde_json::from_str(raw).unwrap();
        assert_eq!(serde_json::to_string(&v).unwrap(), raw);
    }
}
