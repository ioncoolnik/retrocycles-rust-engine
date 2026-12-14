//! Strict canonical JSON for C01 attestation messages.
//!
//! The protocol requires one UTF-8 object, no whitespace, no BOM, no trailing
//! newline, printable ASCII string values, RFC 8259 escaping, decimal integers
//! without leading zeroes, and no nulls or floating-point values. Decoding parses
//! under those rules, re-encodes, and callers compare the result byte for byte
//! with the input, so no alternative spelling survives.

use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// A parsed JSON value. Objects keep their source key order, which is what lets
/// the typed decoders enforce the fixed field order of the specification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json {
    Bool(bool),
    Int(i64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

const MAX_DEPTH: usize = 8;

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

/// Parses one canonical message body. Rejects anything the protocol forbids.
pub fn parse(bytes: &[u8]) -> Result<Json, ProtoError> {
    if bytes.is_empty() {
        return fail(ReasonCode::Schema, "empty JSON document");
    }
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        return fail(ReasonCode::Schema, "UTF-8 BOM is not allowed");
    }
    if std::str::from_utf8(bytes).is_err() {
        return fail(ReasonCode::Schema, "document is not valid UTF-8");
    }
    let mut parser = Parser { bytes, pos: 0 };
    let value = parser.parse_value(0)?;
    if parser.pos != bytes.len() {
        return fail(
            ReasonCode::Schema,
            format!("trailing bytes after JSON value at offset {}", parser.pos),
        );
    }
    Ok(value)
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect_byte(&mut self, byte: u8) -> Result<(), ProtoError> {
        match self.peek() {
            Some(found) if found == byte => {
                self.pos += 1;
                Ok(())
            }
            Some(found) => fail(
                ReasonCode::Schema,
                format!(
                    "expected '{}' at offset {}, found '{}'",
                    byte as char, self.pos, found as char
                ),
            ),
            None => fail(
                ReasonCode::Schema,
                format!("expected '{}' at end of document", byte as char),
            ),
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Json, ProtoError> {
        if depth > MAX_DEPTH {
            return fail(ReasonCode::Schema, "JSON nesting is too deep");
        }
        match self.peek() {
            Some(b'{') => self.parse_object(depth),
            Some(b'[') => self.parse_array(depth),
            Some(b'"') => Ok(Json::Str(self.parse_string()?)),
            Some(b't') => self.parse_literal(b"true", Json::Bool(true)),
            Some(b'f') => self.parse_literal(b"false", Json::Bool(false)),
            Some(b'n') => fail(ReasonCode::Schema, "null values are not allowed"),
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.parse_number(),
            Some(byte) if is_whitespace(byte) => fail(
                ReasonCode::Schema,
                format!("whitespace at offset {} is not canonical", self.pos),
            ),
            Some(byte) => fail(
                ReasonCode::Schema,
                format!("unexpected byte '{}' at offset {}", byte as char, self.pos),
            ),
            None => fail(ReasonCode::Schema, "unexpected end of document"),
        }
    }

    fn parse_literal(&mut self, literal: &[u8], value: Json) -> Result<Json, ProtoError> {
        let end = self.pos + literal.len();
        if self.bytes.len() < end || &self.bytes[self.pos..end] != literal {
            return fail(
                ReasonCode::Schema,
                format!("invalid literal at offset {}", self.pos),
            );
        }
        self.pos = end;
        Ok(value)
    }

    fn parse_object(&mut self, depth: usize) -> Result<Json, ProtoError> {
        self.expect_byte(b'{')?;
        let mut entries: Vec<(String, Json)> = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(entries));
        }
        loop {
            let key = self.parse_string()?;
            if entries.iter().any(|(existing, _)| existing == &key) {
                return fail(ReasonCode::Schema, format!("duplicate key \"{key}\""));
            }
            self.expect_byte(b':')?;
            let value = self.parse_value(depth + 1)?;
            entries.push((key, value));
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(entries));
                }
                Some(byte) => {
                    return fail(
                        ReasonCode::Schema,
                        format!(
                            "expected ',' or '}}' at offset {}, found '{}'",
                            self.pos, byte as char
                        ),
                    );
                }
                None => return fail(ReasonCode::Schema, "unterminated JSON object"),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Json, ProtoError> {
        self.expect_byte(b'[')?;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.parse_value(depth + 1)?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                Some(byte) => {
                    return fail(
                        ReasonCode::Schema,
                        format!(
                            "expected ',' or ']' at offset {}, found '{}'",
                            self.pos, byte as char
                        ),
                    );
                }
                None => return fail(ReasonCode::Schema, "unterminated JSON array"),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, ProtoError> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        loop {
            let byte = match self.peek() {
                Some(byte) => byte,
                None => return fail(ReasonCode::Schema, "unterminated JSON string"),
            };
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escape = match self.peek() {
                        Some(escape) => escape,
                        None => return fail(ReasonCode::Schema, "unterminated JSON escape"),
                    };
                    self.pos += 1;
                    let decoded = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{0008}',
                        b'f' => '\u{000c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.parse_unicode_escape()?,
                        other => {
                            return fail(
                                ReasonCode::Schema,
                                format!("invalid escape '\\{}'", other as char),
                            );
                        }
                    };
                    if !is_printable_ascii(decoded) {
                        return fail(ReasonCode::Schema, "string values must be printable ASCII");
                    }
                    out.push(decoded);
                }
                byte if is_printable_ascii(byte as char) => out.push(byte as char),
                _ => {
                    return fail(
                        ReasonCode::Schema,
                        format!(
                            "string byte 0x{byte:02x} at offset {} is not printable ASCII",
                            self.pos - 1
                        ),
                    );
                }
            }
        }
    }

    fn parse_unicode_escape(&mut self) -> Result<char, ProtoError> {
        if self.pos + 4 > self.bytes.len() {
            return fail(ReasonCode::Schema, "truncated \\u escape");
        }
        let digits = &self.bytes[self.pos..self.pos + 4];
        let text = std::str::from_utf8(digits)
            .map_err(|_| ProtoError::new(ReasonCode::Schema, "invalid \\u escape"))?;
        let code = u32::from_str_radix(text, 16)
            .map_err(|_| ProtoError::new(ReasonCode::Schema, "invalid \\u escape"))?;
        self.pos += 4;
        char::from_u32(code)
            .ok_or_else(|| ProtoError::new(ReasonCode::Schema, "invalid \\u escape"))
    }

    fn parse_number(&mut self) -> Result<Json, ProtoError> {
        let start = self.pos;
        let negative = if self.peek() == Some(b'-') {
            self.pos += 1;
            true
        } else {
            false
        };
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(byte) if byte.is_ascii_digit()) {
                    return fail(
                        ReasonCode::Schema,
                        format!("number with leading zero at offset {start}"),
                    );
                }
                if negative {
                    return fail(ReasonCode::Schema, "negative zero is not canonical");
                }
            }
            Some(byte) if byte.is_ascii_digit() => {
                while matches!(self.peek(), Some(byte) if byte.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => {
                return fail(
                    ReasonCode::Schema,
                    format!("invalid number at offset {start}"),
                );
            }
        }
        if matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return fail(
                ReasonCode::Schema,
                "only decimal integers are allowed; floating-point values are forbidden",
            );
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| ProtoError::new(ReasonCode::Schema, "invalid number"))?;
        let value: i64 = text.parse().map_err(|_| {
            ProtoError::new(
                ReasonCode::Schema,
                format!("integer {text} is out of range"),
            )
        })?;
        Ok(Json::Int(value))
    }
}

fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

fn is_printable_ascii(ch: char) -> bool {
    matches!(ch, '\u{0020}'..='\u{007e}')
}

fn write_string(out: &mut String, text: &str) -> Result<(), ProtoError> {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            ch if is_printable_ascii(ch) => out.push(ch),
            ch => {
                return fail(
                    ReasonCode::Schema,
                    format!(
                        "string value contains non-printable character U+{:04X}",
                        ch as u32
                    ),
                );
            }
        }
    }
    out.push('"');
    Ok(())
}

/// Encodes a value in canonical form. Objects keep their stored key order.
pub fn to_canonical(value: &Json) -> Result<String, ProtoError> {
    let mut out = String::new();
    write_value(&mut out, value, 0)?;
    Ok(out)
}

fn write_value(out: &mut String, value: &Json, depth: usize) -> Result<(), ProtoError> {
    if depth > MAX_DEPTH {
        return fail(ReasonCode::Schema, "JSON nesting is too deep");
    }
    match value {
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(number) => out.push_str(&number.to_string()),
        Json::Str(text) => write_string(out, text)?,
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item, depth + 1)?;
            }
            out.push(']');
        }
        Json::Object(entries) => {
            out.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key)?;
                out.push(':');
                write_value(out, item, depth + 1)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// Cursor over the fields of one object, enforcing the fixed field order.
pub struct Fields<'a> {
    kind: &'static str,
    entries: &'a [(String, Json)],
    next: usize,
}

impl<'a> Fields<'a> {
    pub fn new(kind: &'static str, value: &'a Json) -> Result<Self, ProtoError> {
        match value {
            Json::Object(entries) => Ok(Self {
                kind,
                entries,
                next: 0,
            }),
            _ => fail(
                ReasonCode::Schema,
                format!("{kind}: expected a JSON object"),
            ),
        }
    }

    /// Takes the next field, which must be `key`.
    pub fn take(&mut self, key: &str) -> Result<&'a Json, ProtoError> {
        match self.entries.get(self.next) {
            None => fail(
                ReasonCode::Schema,
                format!("{}: missing field \"{key}\"", self.kind),
            ),
            Some((found, value)) => {
                if found != key {
                    let out_of_order = self.entries[self.next + 1..]
                        .iter()
                        .any(|(later, _)| later == key);
                    let detail = if out_of_order {
                        format!(
                            "{}: field \"{key}\" is out of order (found \"{found}\" first)",
                            self.kind
                        )
                    } else {
                        format!("{}: expected field \"{key}\", found \"{found}\"", self.kind)
                    };
                    return fail(ReasonCode::Schema, detail);
                }
                self.next += 1;
                Ok(value)
            }
        }
    }

    /// Requires that no field is left over.
    pub fn finish(self) -> Result<(), ProtoError> {
        match self.entries.get(self.next) {
            None => Ok(()),
            Some((found, _)) => fail(
                ReasonCode::Schema,
                format!("{}: unexpected field \"{found}\"", self.kind),
            ),
        }
    }
}

pub fn expect_str<'a>(value: &'a Json, what: &str) -> Result<&'a str, ProtoError> {
    match value {
        Json::Str(text) => Ok(text),
        _ => fail(ReasonCode::Schema, format!("{what}: expected a string")),
    }
}

pub fn expect_bool(value: &Json, what: &str) -> Result<bool, ProtoError> {
    match value {
        Json::Bool(flag) => Ok(*flag),
        _ => fail(ReasonCode::Schema, format!("{what}: expected a boolean")),
    }
}

pub fn expect_array<'a>(value: &'a Json, what: &str) -> Result<&'a [Json], ProtoError> {
    match value {
        Json::Array(items) => Ok(items),
        _ => fail(ReasonCode::Schema, format!("{what}: expected an array")),
    }
}

pub fn expect_u64(value: &Json, what: &str) -> Result<u64, ProtoError> {
    match value {
        Json::Int(number) if *number >= 0 => Ok(*number as u64),
        Json::Int(_) => fail(
            ReasonCode::Schema,
            format!("{what}: expected a non-negative integer"),
        ),
        _ => fail(ReasonCode::Schema, format!("{what}: expected an integer")),
    }
}

pub fn expect_u32(value: &Json, what: &str) -> Result<u32, ProtoError> {
    let number = expect_u64(value, what)?;
    u32::try_from(number).map_err(|_| {
        ProtoError::new(
            ReasonCode::Schema,
            format!("{what}: {number} does not fit in u32"),
        )
    })
}

pub fn expect_i32(value: &Json, what: &str) -> Result<i32, ProtoError> {
    match value {
        Json::Int(number) => i32::try_from(*number).map_err(|_| {
            ProtoError::new(
                ReasonCode::Schema,
                format!("{what}: {number} does not fit in i32"),
            )
        }),
        _ => fail(ReasonCode::Schema, format!("{what}: expected an integer")),
    }
}

/// Encodes bytes as lowercase hex.
pub fn encode_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Decodes lowercase hex of exactly `expected_bytes` bytes.
pub fn decode_hex(text: &str, expected_bytes: usize, what: &str) -> Result<Vec<u8>, ProtoError> {
    if text.len() != expected_bytes * 2 {
        return fail(
            ReasonCode::Schema,
            format!(
                "{what}: expected {} hex characters, found {}",
                expected_bytes * 2,
                text.len()
            ),
        );
    }
    let mut out = Vec::with_capacity(expected_bytes);
    for pair in text.as_bytes().chunks(2) {
        let high = hex_digit(pair[0], what)?;
        let low = hex_digit(pair[1], what)?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn hex_digit(byte: u8, what: &str) -> Result<u8, ProtoError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => fail(ReasonCode::Schema, format!("{what}: hex must be lowercase")),
        _ => fail(
            ReasonCode::Schema,
            format!("{what}: invalid hex character '{}'", byte as char),
        ),
    }
}
