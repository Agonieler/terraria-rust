//! Localization objects are flattened to dotted keys for lookup. The same
//! small JSON subset handles manifest arrays and unsigned integer fields.
use crate::{Error, Result};
use std::collections::BTreeMap;

pub type Dictionary = BTreeMap<String, String>;

pub fn parse(text: &str) -> Result<Dictionary> {
    fn flatten(
        prefix: &str,
        object: BTreeMap<String, Value>,
        result: &mut Dictionary,
    ) -> Result<()> {
        for (key, value) in object {
            let key = if prefix.is_empty() {
                key
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                Value::Object(child) => flatten(&key, child, result)?,
                Value::String(s) => {
                    if result.insert(key, s).is_some() {
                        return Err(Error("ambiguous localization key"));
                    }
                }
                _ => return Err(Error("expected localization string or object")),
            }
        }
        Ok(())
    }
    let mut result = Dictionary::new();
    flatten("", json(text)?.object()?, &mut result)?;
    Ok(result)
}

pub(crate) enum Value {
    String(String),
    Number(u64),
    Object(BTreeMap<String, Value>),
    Array(Vec<Value>),
}

impl Value {
    pub(crate) fn object(self) -> Result<BTreeMap<String, Value>> {
        match self {
            Self::Object(obj) => Ok(obj),
            _ => Err(Error("expected JSON object")),
        }
    }
}

pub(crate) fn json(text: &str) -> Result<Value> {
    let mut p = Parser(
        text.strip_prefix('\u{feff}')
            .unwrap_or(text)
            .chars()
            .peekable(),
    );
    let value = p.value(0)?;
    p.space();
    if p.0.next().is_some() {
        return Err(Error("trailing JSON input"));
    }
    Ok(value)
}

struct Parser<'a>(std::iter::Peekable<std::str::Chars<'a>>);

impl Parser<'_> {
    fn space(&mut self) {
        while self
            .0
            .next_if(|c| matches!(c, ' ' | '\r' | '\n' | '\t'))
            .is_some()
        {}
    }

    fn eat(&mut self, c: char) -> bool {
        self.space();
        self.0.next_if_eq(&c).is_some()
    }

    fn require(&mut self, c: char) -> Result<()> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(Error("invalid JSON syntax"))
        }
    }

    fn hex(&mut self) -> Result<u32> {
        let mut n = 0;
        for _ in 0..4 {
            n = n * 16
                + self
                    .0
                    .next()
                    .and_then(|c| c.to_digit(16))
                    .ok_or(Error("invalid JSON Unicode escape"))?;
        }
        Ok(n)
    }

    fn unicode(&mut self) -> Result<char> {
        let mut n = self.hex()?;
        if (0xd800..=0xdbff).contains(&n) {
            if self.0.next() != Some('\\') || self.0.next() != Some('u') {
                return Err(Error("missing low surrogate"));
            }
            let low = self.hex()?;
            if !(0xdc00..=0xdfff).contains(&low) {
                return Err(Error("invalid low surrogate"));
            }
            n = 0x10000 + (n - 0xd800) * 1024 + low - 0xdc00;
        }
        char::from_u32(n).ok_or(Error("invalid Unicode scalar"))
    }

    fn string(&mut self) -> Result<String> {
        self.require('"')?;
        let mut out = String::new();
        loop {
            let c = match self.0.next() {
                Some('"') => return Ok(out),
                Some('\\') => match self.0.next() {
                    Some(c @ ('"' | '\\' | '/')) => c,
                    Some('b') => '\x08',
                    Some('f') => '\x0c',
                    Some('n') => '\n',
                    Some('r') => '\r',
                    Some('t') => '\t',
                    Some('u') => self.unicode()?,
                    _ => return Err(Error("invalid JSON escape")),
                },
                Some(c) if c >= ' ' => c,
                _ => return Err(Error("invalid JSON string")),
            };
            out.push(c);
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > 64 {
            return Err(Error("JSON nesting limit exceeded"));
        }
        self.space();
        match self.0.peek() {
            Some('"') => Ok(Value::String(self.string()?)),
            Some('{') => {
                self.0.next();
                let mut obj = BTreeMap::new();
                if !self.eat('}') {
                    loop {
                        let key = self.string()?;
                        self.require(':')?;
                        if obj.insert(key, self.value(depth + 1)?).is_some() {
                            return Err(Error("duplicate JSON key"));
                        }
                        if self.eat('}') {
                            break;
                        }
                        self.require(',')?;
                    }
                }
                Ok(Value::Object(obj))
            }
            Some('[') => {
                self.0.next();
                let mut values = Vec::new();
                if !self.eat(']') {
                    loop {
                        values.push(self.value(depth + 1)?);
                        if self.eat(']') {
                            break;
                        }
                        self.require(',')?;
                    }
                }
                Ok(Value::Array(values))
            }
            Some('0') => {
                self.0.next();
                Ok(Value::Number(0))
            }
            Some('1'..='9') => {
                let mut n = 0u64;
                while let Some(c) = self.0.next_if(char::is_ascii_digit) {
                    n = n
                        .checked_mul(10)
                        .and_then(|n| n.checked_add(c as u64 - '0' as u64))
                        .ok_or(Error("JSON integer overflow"))?;
                }
                Ok(Value::Number(n))
            }
            _ => Err(Error("unsupported JSON value")),
        }
    }
}
