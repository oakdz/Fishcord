// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! One value type for both gateway encodings (JSON and Erlang ETF), so plugins are written once.
//!
//! ETF keeps details JSON doesn't have (atoms vs binaries, 64-bit integers instead of string snowflakes).
//! Values remember those details, so a payload decoded from ETF encodes back to the same shape.

use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::ser::{Error, SerializeMap};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Int(i64),
    Big(i128),
    Float(f64),
    Str(String),
    Atom(String),
    Bin(Vec<u8>),
    Charlist(Vec<u8>),
    List(Vec<Val>),
    Tuple(Vec<Val>),
    Map(Vec<(Val, Val)>),
}

impl Val {
    pub fn map() -> Val {
        Val::Map(Vec::new())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) | Val::Atom(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Val::Int(n) => Some(*n),
            Val::Big(n) => i64::try_from(*n).ok(),
            Val::Float(f) if f.fract() == 0.0 => Some(*f as i64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Val::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Discord IDs: strings in JSON, integers in ETF.
    pub fn snowflake(&self) -> Option<u64> {
        match self {
            Val::Str(s) => s.parse().ok(),
            Val::Int(n) => u64::try_from(*n).ok(),
            Val::Big(n) => u64::try_from(*n).ok(),
            _ => None,
        }
    }

    pub fn as_list(&self) -> &[Val] {
        match self {
            Val::List(v) | Val::Tuple(v) => v,
            _ => &[],
        }
    }

    pub fn as_list_mut(&mut self) -> Option<&mut Vec<Val>> {
        match self {
            Val::List(v) => Some(v),
            _ => None,
        }
    }

    fn key_is(k: &Val, key: &str) -> bool {
        match k {
            Val::Str(s) | Val::Atom(s) => s == key,
            Val::Bin(b) => b == key.as_bytes(),
            _ => false,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Val> {
        match self {
            Val::Map(m) => m.iter().find(|(k, _)| Self::key_is(k, key)).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Val> {
        match self {
            Val::Map(m) => m
                .iter_mut()
                .find(|(k, _)| Self::key_is(k, key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Path lookup: `v.at(&["d", "user", "id"])`.
    pub fn at(&self, path: &[&str]) -> Option<&Val> {
        path.iter().try_fold(self, |v, k| v.get(k))
    }

    pub fn str_at(&self, path: &[&str]) -> Option<&str> {
        self.at(path).and_then(Val::as_str)
    }

    pub fn id_at(&self, path: &[&str]) -> Option<u64> {
        self.at(path).and_then(Val::snowflake)
    }

    /// Set a key in a map, keeping the key style (atom or string) the map already uses.
    pub fn set(&mut self, key: &str, val: Val) {
        if let Val::Map(m) = self {
            if let Some(slot) = m.iter_mut().find(|(k, _)| Self::key_is(k, key)) {
                slot.1 = val;
                return;
            }
            let k = match m.first() {
                Some((Val::Atom(_), _)) => Val::Atom(key.into()),
                _ => Val::Str(key.into()),
            };
            m.push((k, val));
        }
    }

    /// Rewrite a string field. Returns true if that changed it.
    pub fn edit_str(&mut self, key: &str, f: impl FnOnce(&str) -> String) -> bool {
        let Some(old) = self.get(key).and_then(Val::as_str) else {
            return false;
        };
        let new = f(old);
        if new == old {
            return false;
        }
        self.set(key, Val::Str(new));
        true
    }

    /// Empty a list field. Returns true if there was something in it.
    pub fn clear_list(&mut self, key: &str) -> bool {
        match self.get_mut(key) {
            Some(Val::List(v)) if !v.is_empty() => {
                v.clear();
                true
            }
            _ => false,
        }
    }

    /// Null a field. Returns true if it was there and held something.
    pub fn null(&mut self, key: &str) -> bool {
        match self.get_mut(key) {
            Some(v) if *v != Val::Null => {
                *v = Val::Null;
                true
            }
            _ => false,
        }
    }

    /// A string of the same kind as `self` (an atom stays an atom), for replacing e.g. the event name.
    pub fn str_like(&self, s: &str) -> Val {
        match self {
            Val::Atom(_) => Val::Atom(s.into()),
            _ => Val::Str(s.into()),
        }
    }

    /// The gateway opcode of a payload.
    pub fn op(&self) -> Option<i64> {
        self.get("op").and_then(Val::as_i64)
    }
}

// ---- JSON ------------------------------------------------------------------------------------------
//
// Read and written directly, without an intermediate `serde_json::Value`: the first gateway payload of
// a big account is tens of megabytes. Keys keep their order.

impl<'de> Deserialize<'de> for Val {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Val, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Val;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON value")
            }
            fn visit_unit<E>(self) -> Result<Val, E> {
                Ok(Val::Null)
            }
            fn visit_bool<E>(self, b: bool) -> Result<Val, E> {
                Ok(Val::Bool(b))
            }
            fn visit_i64<E>(self, n: i64) -> Result<Val, E> {
                Ok(Val::Int(n))
            }
            fn visit_u64<E>(self, n: u64) -> Result<Val, E> {
                Ok(i64::try_from(n).map_or(Val::Big(n.into()), Val::Int))
            }
            fn visit_f64<E>(self, f: f64) -> Result<Val, E> {
                Ok(Val::Float(f))
            }
            fn visit_str<E>(self, s: &str) -> Result<Val, E> {
                Ok(Val::Str(s.to_string()))
            }
            fn visit_string<E>(self, s: String) -> Result<Val, E> {
                Ok(Val::Str(s))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Val, A::Error> {
                let mut list = Vec::new();
                while let Some(v) = a.next_element()? {
                    list.push(v);
                }
                Ok(Val::List(list))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Val, A::Error> {
                let mut map = Vec::new();
                while let Some((k, v)) = a.next_entry::<String, Val>()? {
                    map.push((Val::Str(k), v));
                }
                Ok(Val::Map(map))
            }
        }
        d.deserialize_any(V)
    }
}

impl Serialize for Val {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Val::Null => s.serialize_unit(),
            Val::Bool(b) => s.serialize_bool(*b),
            Val::Int(n) => s.serialize_i64(*n),
            Val::Big(n) => match u64::try_from(*n) {
                Ok(n) => s.serialize_u64(n),
                Err(_) => s.collect_str(n),
            },
            Val::Float(f) => s.serialize_f64(*f),
            Val::Str(t) | Val::Atom(t) => s.serialize_str(t),
            Val::Bin(b) | Val::Charlist(b) => s.serialize_str(&String::from_utf8_lossy(b)),
            Val::List(v) | Val::Tuple(v) => s.collect_seq(v),
            Val::Map(m) => {
                let mut map = s.serialize_map(Some(m.len()))?;
                for (k, v) in m {
                    match k {
                        Val::Str(t) | Val::Atom(t) => map.serialize_entry(t, v)?,
                        Val::Bin(b) => map.serialize_entry(&String::from_utf8_lossy(b), v)?,
                        other => {
                            let key = serde_json::to_string(other).map_err(S::Error::custom)?;
                            map.serialize_entry(&key, v)?;
                        }
                    }
                }
                map.end()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip_keeps_order_and_ids() {
        let src = r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"1170000000000000000","n":1.5}}"#;
        let v: Val = serde_json::from_str(src).unwrap();
        assert_eq!(v.id_at(&["d", "id"]), Some(1170000000000000000));
        assert_eq!(serde_json::to_string(&v).unwrap(), src);
    }

    #[test]
    fn json_keeps_every_kind_of_value() {
        let src = r#"{"n":null,"b":[true,false],"i":-5,"u":18446744073709551615,"f":1.0,"s":"\n\"é","m":{}}"#;
        let v: Val = serde_json::from_str(src).unwrap();
        assert_eq!(v.get("u"), Some(&Val::Big(u64::MAX as i128)));
        assert_eq!(serde_json::to_string(&v).unwrap(), src);
        // Things only ETF has still come out as valid JSON.
        let odd = Val::Map(vec![
            (Val::Int(7), Val::Big(1 << 70)),
            (Val::Bin(vec![b'k']), Val::Float(f64::NAN)),
        ]);
        assert_eq!(
            serde_json::to_string(&odd).unwrap(),
            r#"{"7":"1180591620717411303424","k":null}"#
        );
    }

    #[test]
    fn field_helpers_report_changes() {
        let mut v: Val = serde_json::from_str(r#"{"t":"a","l":[1],"x":1}"#).unwrap();
        assert!(v.edit_str("t", |s| s.to_uppercase()));
        assert!(!v.edit_str("t", str::to_uppercase));
        assert!(!v.edit_str("x", str::to_uppercase) && !v.edit_str("none", str::to_uppercase));
        assert!(v.clear_list("l") && !v.clear_list("l"));
        assert!(v.null("x") && !v.null("x") && !v.null("none"));
    }

    #[test]
    fn set_keeps_key_style() {
        let mut m = Val::Map(vec![(Val::Atom("a".into()), Val::Int(1))]);
        m.set("b", Val::Int(2));
        assert!(matches!(m, Val::Map(ref v) if v[1].0 == Val::Atom("b".into())));
        m.set("a", Val::Int(3));
        assert_eq!(m.get("a"), Some(&Val::Int(3)));
    }
}
