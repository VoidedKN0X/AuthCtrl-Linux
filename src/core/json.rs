// SPDX-License-Identifier: GPL-3.0-only
//! A small JSON reader and writer (Json.kt), enough for the vault and the import/export formats.
//! Objects keep their field order and numbers keep their original text, so large counters and
//! Aegis's own files survive a round trip exactly.

use crate::FormatError;

#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    /// The number as written.
    Num(String),
    Str(String),
    Arr(Vec<J>),
    Obj(JObj),
}

/// An object: its fields in the order they came (or were added).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct JObj {
    pub fields: Vec<(String, J)>,
}

impl JObj {
    pub fn new() -> JObj {
        JObj { fields: Vec::new() }
    }

    pub fn get(&self, key: &str) -> Option<&J> {
        // The first one, as a map built in order would keep (duplicate names are rare).
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Present and not null.
    pub fn has(&self, key: &str) -> bool {
        matches!(self.get(key), Some(v) if *v != J::Null)
    }

    pub fn set(&mut self, key: &str, v: impl Into<J>) {
        let v = v.into();
        if let Some(slot) = self.fields.iter_mut().find(|(k, _)| k == key) {
            slot.1 = v;
        } else {
            self.fields.push((key.to_string(), v));
        }
    }

    /// Adds a field (builder style).
    pub fn with(mut self, key: &str, v: impl Into<J>) -> JObj {
        self.fields.push((key.to_string(), v.into()));
        self
    }

    pub fn str(&self, key: &str) -> Result<String, FormatError> {
        self.opt_str(key).ok_or_else(|| FormatError::new(format!("Missing text \"{key}\"")))
    }

    pub fn opt_str(&self, key: &str) -> Option<String> {
        match self.get(key) {
            Some(J::Str(s)) => Some(s.clone()),
            _ => None,
        }
    }

    pub fn long(&self, key: &str) -> Result<i64, FormatError> {
        self.opt_long(key).ok_or_else(|| FormatError::new(format!("Missing number \"{key}\"")))
    }

    pub fn opt_long(&self, key: &str) -> Option<i64> {
        match self.get(key) {
            Some(J::Num(raw)) => raw.parse::<i64>().ok().or_else(|| raw.parse::<f64>().ok().filter(|d| d.is_finite()).map(|d| d as i64)),
            Some(J::Str(s)) => s.trim().parse::<i64>().ok(),
            _ => None,
        }
    }

    pub fn int(&self, key: &str) -> Result<i32, FormatError> {
        Ok(self.long(key)? as i32)
    }

    pub fn opt_int(&self, key: &str) -> Option<i32> {
        self.opt_long(key).map(|v| v as i32)
    }

    pub fn opt_bool(&self, key: &str) -> Option<bool> {
        match self.get(key) {
            Some(J::Bool(b)) => Some(*b),
            _ => None,
        }
    }

    pub fn obj(&self, key: &str) -> Result<&JObj, FormatError> {
        self.opt_obj(key).ok_or_else(|| FormatError::new(format!("Missing object \"{key}\"")))
    }

    pub fn opt_obj(&self, key: &str) -> Option<&JObj> {
        match self.get(key) {
            Some(J::Obj(o)) => Some(o),
            _ => None,
        }
    }

    pub fn arr(&self, key: &str) -> Result<&Vec<J>, FormatError> {
        self.opt_arr(key).ok_or_else(|| FormatError::new(format!("Missing list \"{key}\"")))
    }

    pub fn opt_arr(&self, key: &str) -> Option<&Vec<J>> {
        match self.get(key) {
            Some(J::Arr(a)) => Some(a),
            _ => None,
        }
    }
}

impl J {
    pub fn as_obj(&self) -> Option<&JObj> {
        match self {
            J::Obj(o) => Some(o),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&Vec<J>> {
        match self {
            J::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            J::Num(raw) => raw.parse::<i64>().ok().or_else(|| raw.parse::<f64>().ok().filter(|d| d.is_finite()).map(|d| d as i64)),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            J::Num(raw) => raw.parse::<f64>().ok(),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            J::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

impl From<&str> for J {
    fn from(s: &str) -> J {
        J::Str(s.to_string())
    }
}
impl From<String> for J {
    fn from(s: String) -> J {
        J::Str(s)
    }
}
impl From<&String> for J {
    fn from(s: &String) -> J {
        J::Str(s.clone())
    }
}
impl From<bool> for J {
    fn from(b: bool) -> J {
        J::Bool(b)
    }
}
impl From<i32> for J {
    fn from(v: i32) -> J {
        J::Num(v.to_string())
    }
}
impl From<i64> for J {
    fn from(v: i64) -> J {
        J::Num(v.to_string())
    }
}
impl From<u32> for J {
    fn from(v: u32) -> J {
        J::Num(v.to_string())
    }
}
impl From<f64> for J {
    fn from(v: f64) -> J {
        J::Num(if v.is_finite() { v.to_string() } else { "0".into() })
    }
}
impl From<JObj> for J {
    fn from(o: JObj) -> J {
        J::Obj(o)
    }
}
impl From<Vec<J>> for J {
    fn from(a: Vec<J>) -> J {
        J::Arr(a)
    }
}
impl<T: Into<J>> From<Option<T>> for J {
    fn from(o: Option<T>) -> J {
        o.map(Into::into).unwrap_or(J::Null)
    }
}

pub fn parse(text: &str) -> Result<J, FormatError> {
    let mut p = Parser { s: text.as_bytes(), text, i: 0 };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(FormatError::new(format!("Unexpected text after JSON at {}", p.i)));
    }
    Ok(v)
}

pub fn parse_object(text: &str) -> Result<JObj, FormatError> {
    match parse(text)? {
        J::Obj(o) => Ok(o),
        _ => Err(FormatError::new("Not a JSON object")),
    }
}

/// Writes [v] indented with [indent] spaces (Aegis's own exports use 4; 0 is compact).
pub fn write(v: &J, indent: usize) -> String {
    let mut out = String::new();
    write_into(&mut out, v, indent, 0);
    out
}

fn newline(out: &mut String, indent: usize, depth: usize) {
    if indent == 0 {
        return;
    }
    out.push('\n');
    for _ in 0..indent * depth {
        out.push(' ');
    }
}

fn write_into(out: &mut String, v: &J, indent: usize, depth: usize) {
    match v {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Num(raw) => out.push_str(raw),
        J::Str(s) => quote(out, s),
        J::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                write_into(out, item, indent, depth + 1);
            }
            newline(out, indent, depth);
            out.push(']');
        }
        J::Obj(o) => {
            if o.fields.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, item)) in o.fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                quote(out, k);
                out.push_str(if indent > 0 { ": " } else { ":" });
                write_into(out, item, indent, depth + 1);
            }
            newline(out, indent, depth);
            out.push('}');
        }
    }
}

fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    s: &'a [u8],
    text: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        loop {
            if self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\n' | b'\r' | b'\t') {
                self.i += 1;
            } else if self.text[self.i..].starts_with('\u{feff}') {
                self.i += 3;
            } else {
                break;
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<J, FormatError> {
        if depth > 64 {
            return Err(FormatError::new("JSON nested too deeply"));
        }
        let Some(&c) = self.s.get(self.i) else { return Err(FormatError::new("Unexpected end of JSON")) };
        match c {
            b'{' => self.obj(depth),
            b'[' => self.arr(depth),
            b'"' => Ok(J::Str(self.string()?)),
            b't' => self.word("true", J::Bool(true)),
            b'f' => self.word("false", J::Bool(false)),
            b'n' => self.word("null", J::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err(FormatError::new(format!("Unexpected character in JSON at {}", self.i))),
        }
    }

    fn word(&mut self, w: &str, v: J) -> Result<J, FormatError> {
        if !self.s[self.i..].starts_with(w.as_bytes()) {
            return Err(FormatError::new(format!("Bad JSON at {}", self.i)));
        }
        self.i += w.len();
        Ok(v)
    }

    fn number(&mut self) -> Result<J, FormatError> {
        let start = self.i;
        if self.s[self.i] == b'-' {
            self.i += 1;
        }
        while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
            self.i += 1;
        }
        let raw = &self.text[start..self.i];
        if raw.parse::<f64>().is_err() {
            return Err(FormatError::new(format!("Bad number in JSON at {start}")));
        }
        Ok(J::Num(raw.to_string()))
    }

    fn string(&mut self) -> Result<String, FormatError> {
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(&c) = self.s.get(self.i) else { return Err(FormatError::new("Unterminated text in JSON")) };
            match c {
                b'"' => {
                    self.i += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.i += 1;
                    let Some(&e) = self.s.get(self.i) else { return Err(FormatError::new("Bad escape in JSON")) };
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut code = self.hex4()?;
                            // A surrogate pair (two \u escapes) is one character.
                            if (0xD800..0xDC00).contains(&code) && self.s[self.i..].starts_with(b"\\u") {
                                let save = self.i;
                                self.i += 2;
                                let low = self.hex4()?;
                                if (0xDC00..0xE000).contains(&low) {
                                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                } else {
                                    self.i = save;
                                }
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(FormatError::new("Bad escape in JSON")),
                    }
                }
                _ => {
                    // A whole UTF-8 character.
                    let ch = self.text[self.i..].chars().next().unwrap_or('\u{fffd}');
                    out.push(ch);
                    self.i += ch.len_utf8();
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, FormatError> {
        let h = self.text.get(self.i..self.i + 4).ok_or_else(|| FormatError::new("Bad escape in JSON"))?;
        let v = u32::from_str_radix(h, 16).map_err(|_| FormatError::new("Bad escape in JSON"))?;
        self.i += 4;
        Ok(v)
    }

    fn arr(&mut self, depth: usize) -> Result<J, FormatError> {
        self.i += 1;
        let mut items = Vec::new();
        self.ws();
        if self.s.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(J::Arr(items));
        }
        loop {
            self.ws();
            items.push(self.value(depth + 1)?);
            self.ws();
            let Some(&c) = self.s.get(self.i) else { return Err(FormatError::new("Unterminated list in JSON")) };
            self.i += 1;
            match c {
                b',' => continue,
                b']' => return Ok(J::Arr(items)),
                _ => return Err(FormatError::new(format!("Expected , or ] in JSON at {}", self.i - 1))),
            }
        }
    }

    fn obj(&mut self, depth: usize) -> Result<J, FormatError> {
        self.i += 1;
        let mut o = JObj::new();
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(J::Obj(o));
        }
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return Err(FormatError::new(format!("Expected a name in JSON at {}", self.i)));
            }
            let key = self.string()?;
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return Err(FormatError::new(format!("Expected : in JSON at {}", self.i)));
            }
            self.i += 1;
            self.ws();
            let v = self.value(depth + 1)?;
            // A repeated name: the last one wins (LinkedHashMap.put).
            o.set(&key, v);
            self.ws();
            let Some(&c) = self.s.get(self.i) else { return Err(FormatError::new("Unterminated object in JSON")) };
            self.i += 1;
            match c {
                b',' => continue,
                b'}' => return Ok(J::Obj(o)),
                _ => return Err(FormatError::new(format!("Expected , or }} in JSON at {}", self.i - 1))),
            }
        }
    }
}
