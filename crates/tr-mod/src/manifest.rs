//! JSON, data-driven mod definitions, and deterministic runtime IDs.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModFormatError(pub String);

impl fmt::Display for ModFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ModFormatError {}

type Result<T> = std::result::Result<T, ModFormatError>;
type Object = BTreeMap<String, JsonValue>;

/// Keep integers exact, including the entire unsigned 64-bit price range.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Integer(i128),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
}

pub fn parse_json(input: &str) -> Result<JsonValue> {
    let mut parser = Parser { input, pos: 0 };
    let value = parser.value(0)?;
    parser.whitespace();
    if parser.pos != input.len() {
        return Err(parser.error("trailing data"));
    }
    Ok(value)
}

impl Parser<'_> {
    fn error(&self, message: &str) -> ModFormatError {
        ModFormatError(format!("{message} at byte {}", self.pos))
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<JsonValue> {
        if depth > 96 {
            return Err(self.error("JSON nesting limit exceeded"));
        }
        self.whitespace();
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                self.whitespace();
                let mut map = Object::new();
                if !self.eat(b'}') {
                    loop {
                        self.whitespace();
                        let key = self.string()?;
                        self.whitespace();
                        if !self.eat(b':') {
                            return Err(self.error("expected ':'"));
                        }
                        if map.insert(key, self.value(depth + 1)?).is_some() {
                            return Err(self.error("duplicate object key"));
                        }
                        self.whitespace();
                        if self.eat(b'}') {
                            break;
                        }
                        if !self.eat(b',') {
                            return Err(self.error("expected ',' or '}'"));
                        }
                    }
                }
                Ok(JsonValue::Object(map))
            }
            Some(b'[') => {
                self.pos += 1;
                self.whitespace();
                let mut values = Vec::new();
                if !self.eat(b']') {
                    loop {
                        values.push(self.value(depth + 1)?);
                        self.whitespace();
                        if self.eat(b']') {
                            break;
                        }
                        if !self.eat(b',') {
                            return Err(self.error("expected ',' or ']'"));
                        }
                    }
                }
                Ok(JsonValue::Array(values))
            }
            Some(b'"') => self.string().map(JsonValue::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => {
                for (literal, value) in [
                    ("true", JsonValue::Bool(true)),
                    ("false", JsonValue::Bool(false)),
                    ("null", JsonValue::Null),
                ] {
                    if self.input[self.pos..].starts_with(literal) {
                        self.pos += literal.len();
                        return Ok(value);
                    }
                }
                Err(self.error("expected JSON value"))
            }
        }
    }

    fn digits(&mut self) -> Result<()> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error("expected digit"));
        }
        Ok(())
    }

    fn number(&mut self) -> Result<JsonValue> {
        let start = self.pos;
        self.eat(b'-');
        if !self.eat(b'0') {
            self.digits()?;
        }
        let fraction = self.eat(b'.');
        if fraction {
            self.digits()?;
        }
        let exponent = self.eat(b'e') || self.eat(b'E');
        if exponent {
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            self.digits()?;
        }
        let token = &self.input[start..self.pos];
        if !fraction && !exponent {
            return token
                .parse()
                .map(JsonValue::Integer)
                .map_err(|_| self.error("integer out of range"));
        }
        token
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(JsonValue::Number)
            .ok_or_else(|| self.error("number out of range"))
    }

    fn hex4(&mut self) -> Result<u32> {
        let mut code = 0;
        for _ in 0..4 {
            let digit = self
                .peek()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or_else(|| self.error("invalid Unicode escape"))?;
            code = code * 16 + digit;
            self.pos += 1;
        }
        Ok(code)
    }

    fn unicode(&mut self) -> Result<char> {
        let mut code = self.hex4()?;
        if (0xd800..=0xdbff).contains(&code) {
            if !self.eat(b'\\') || !self.eat(b'u') {
                return Err(self.error("expected low surrogate"));
            }
            let low = self.hex4()?;
            if !(0xdc00..=0xdfff).contains(&low) {
                return Err(self.error("invalid low surrogate"));
            }
            code = 0x10000 + (code - 0xd800) * 1024 + low - 0xdc00;
        }
        char::from_u32(code).ok_or_else(|| self.error("invalid Unicode scalar"))
    }

    fn string(&mut self) -> Result<String> {
        if !self.eat(b'"') {
            return Err(self.error("expected string"));
        }
        let mut text = String::new();
        loop {
            let start = self.pos;
            while matches!(self.peek(), Some(b) if b >= 32 && b != b'"' && b != b'\\') {
                self.pos += 1;
            }
            // ASCII delimiters always fall on UTF-8 boundaries.
            text.push_str(&self.input[start..self.pos]);
            if self.eat(b'"') {
                return Ok(text);
            }
            if !self.eat(b'\\') {
                return Err(self.error("unterminated string or unescaped control character"));
            }
            let escape = self.peek().ok_or_else(|| self.error("missing escape"))?;
            self.pos += 1;
            text.push(match escape {
                b'"' | b'/' | b'\\' => char::from(escape),
                b'b' => '\x08',
                b'f' => '\x0c',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => self.unicode()?,
                _ => return Err(self.error("invalid escape")),
            });
        }
    }
}

fn quote(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\x1f' => write!(out, "\\u{:04x}", ch as u32).unwrap(),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

/// Canonical key order and two-space indentation keep files reproducible.
pub fn to_json_pretty(value: &JsonValue) -> String {
    fn render(out: &mut String, value: &JsonValue, depth: usize) {
        let entry = |out: &mut String, i, key: Option<&str>, value| {
            if i != 0 {
                out.push(',');
            }
            out.push('\n');
            out.push_str(&"  ".repeat(depth + 1));
            if let Some(key) = key {
                quote(out, key);
                out.push_str(": ");
            }
            render(out, value, depth + 1);
        };
        let (end, empty) = match value {
            JsonValue::Null => return out.push_str("null"),
            JsonValue::Bool(v) => return out.push_str(if *v { "true" } else { "false" }),
            JsonValue::Integer(v) => return write!(out, "{v}").unwrap(),
            JsonValue::Number(v) if v.is_finite() => return write!(out, "{v:?}").unwrap(),
            JsonValue::Number(_) => return out.push_str("null"),
            JsonValue::String(s) => return quote(out, s),
            JsonValue::Array(values) => {
                out.push('[');
                for (i, value) in values.iter().enumerate() {
                    entry(out, i, None, value);
                }
                (']', values.is_empty())
            }
            JsonValue::Object(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    entry(out, i, Some(key), value);
                }
                ('}', map.is_empty())
            }
        };
        if !empty {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
        out.push(end);
    }
    let mut out = String::new();
    render(&mut out, value, 0);
    out
}

// Local codecs keep field names, defaults and checked conversions together.
trait JsonField: Sized {
    fn read(value: &JsonValue) -> Result<Self>;
    fn json(&self) -> JsonValue;
}

macro_rules! integer {
    ($($ty:ty),*) => {$(
        impl JsonField for $ty {
            fn read(value: &JsonValue) -> Result<Self> {
                if let JsonValue::Integer(n) = value {
                    if let Ok(n) = Self::try_from(*n) {
                        return Ok(n);
                    }
                }
                Err(ModFormatError(concat!("expected ", stringify!($ty)).into()))
            }
            fn json(&self) -> JsonValue {
                JsonValue::Integer(i128::from(*self))
            }
        }
    )*};
}
integer!(u16, u32, u64, i8, i32);

impl JsonField for f32 {
    fn read(value: &JsonValue) -> Result<Self> {
        let n = match value {
            JsonValue::Integer(n) => *n as f32,
            JsonValue::Number(n) => *n as f32,
            _ => return Err(ModFormatError("expected number".into())),
        };
        if !n.is_finite() {
            return Err(ModFormatError("float out of range".into()));
        }
        Ok(n)
    }
    fn json(&self) -> JsonValue {
        JsonValue::Number(f64::from(*self))
    }
}

impl JsonField for bool {
    fn read(value: &JsonValue) -> Result<Self> {
        match value {
            JsonValue::Bool(b) => Ok(*b),
            _ => Err(ModFormatError("expected boolean".into())),
        }
    }
    fn json(&self) -> JsonValue {
        JsonValue::Bool(*self)
    }
}

impl JsonField for String {
    fn read(value: &JsonValue) -> Result<Self> {
        match value {
            JsonValue::String(s) => Ok(s.clone()),
            _ => Err(ModFormatError("expected string".into())),
        }
    }
    fn json(&self) -> JsonValue {
        JsonValue::String(self.clone())
    }
}

impl<T: JsonField> JsonField for Option<T> {
    fn read(value: &JsonValue) -> Result<Self> {
        match value {
            JsonValue::Null => Ok(None),
            other => T::read(other).map(Some),
        }
    }
    fn json(&self) -> JsonValue {
        self.as_ref().map_or(JsonValue::Null, T::json)
    }
}

impl<T: JsonField> JsonField for Vec<T> {
    fn read(value: &JsonValue) -> Result<Self> {
        let JsonValue::Array(values) = value else {
            return Err(ModFormatError("expected array".into()));
        };
        values
            .iter()
            .enumerate()
            .map(|(i, value)| T::read(value).map_err(|err| ModFormatError(format!("[{i}] {err}"))))
            .collect()
    }
    fn json(&self) -> JsonValue {
        JsonValue::Array(self.iter().map(T::json).collect())
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn valid_key(key: &str) -> bool {
    !key.trim().is_empty() && !key.contains(':')
}

pub(crate) fn valid_path(path: &str) -> bool {
    !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemRef {
    Vanilla(u16),
    Modded { mod_id: String, key: String },
}

impl Default for ItemRef {
    fn default() -> Self {
        Self::Vanilla(0)
    }
}

impl ItemRef {
    fn validate(&self) -> Result<()> {
        if let Self::Modded { mod_id, key } = self {
            if !valid_id(mod_id) || !valid_key(key) {
                return Err(ModFormatError("invalid modded item reference".into()));
            }
        }
        Ok(())
    }
}

impl std::str::FromStr for ItemRef {
    type Err = ModFormatError;
    fn from_str(text: &str) -> Result<Self> {
        if let Some((mod_id, key)) = text.split_once(':') {
            if valid_id(mod_id) && valid_key(key) {
                return Ok(Self::Modded {
                    mod_id: mod_id.into(),
                    key: key.into(),
                });
            }
        } else if text.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(id) = text.parse() {
                return Ok(Self::Vanilla(id));
            }
        }
        Err(ModFormatError(format!("invalid item reference {text:?}")))
    }
}

impl JsonField for ItemRef {
    fn read(value: &JsonValue) -> Result<Self> {
        match value {
            JsonValue::String(s) => s.parse(),
            _ => u16::read(value).map(Self::Vanilla),
        }
    }
    fn json(&self) -> JsonValue {
        match self {
            Self::Vanilla(id) => id.json(),
            Self::Modded { mod_id, key } => JsonValue::String(format!("{mod_id}:{key}")),
        }
    }
}

impl JsonField for (ItemRef, u16) {
    fn read(value: &JsonValue) -> Result<Self> {
        match value {
            JsonValue::Array(pair) if pair.len() == 2 => {
                Ok((ItemRef::read(&pair[0])?, u16::read(&pair[1])?))
            }
            JsonValue::Object(map) => {
                let item = map
                    .get("item")
                    .ok_or_else(|| ModFormatError("missing ingredient item".into()))?;
                let stack = map
                    .get("stack")
                    .or_else(|| map.get("count"))
                    .map(u16::read)
                    .transpose()?
                    .unwrap_or(1);
                Ok((ItemRef::read(item)?, stack))
            }
            _ => Err(ModFormatError("expected ingredient [item, stack]".into())),
        }
    }
    fn json(&self) -> JsonValue {
        JsonValue::Array(vec![self.0.json(), self.1.json()])
    }
}

// Fields without an explicit JSON default are required on disk. Rust callers
// may also construct definitions with struct update syntax and Default.
macro_rules! record {
    (pub struct $name:ident { $(pub $field:ident: $ty:ty $(= $default:expr)?,)* }) => {
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name { $(pub $field: $ty,)* }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: record!(@default $($default)?),)* }
            }
        }

        impl JsonField for $name {
            fn read(value: &JsonValue) -> Result<Self> {
                let JsonValue::Object(map) = value else {
                    return Err(ModFormatError(concat!("expected ", stringify!($name), " object").into()));
                };
                Ok(Self {
                    $($field: match map.get(stringify!($field)) {
                        Some(value) => <$ty>::read(value).map_err(|e|
                            ModFormatError(format!("{}: {e}", stringify!($field))))?,
                        None => record!(@missing $field $($default)?),
                    },)*
                })
            }
            fn json(&self) -> JsonValue {
                JsonValue::Object(BTreeMap::from([
                    $((stringify!($field).into(), self.$field.json()),)*
                ]))
            }
        }
    };
    (@default) => { Default::default() };
    (@default $v:expr) => { $v };
    (@missing $field:ident) => { return Err(ModFormatError(concat!("missing ", stringify!($field)).into())) };
    (@missing $field:ident $v:expr) => { $v };
}

record! {
    pub struct ModItemDef {
        pub key: String,
        pub name: String = String::new(),
        pub tooltip: String = String::new(),
        pub damage: i32 = 0,
        pub damage_class: String = "none".into(),
        pub crit: i32 = 0,
        pub use_time: u16 = 0,
        pub knockback: f32 = 0.0,
        pub pick: u16 = 0,
        pub axe: u16 = 0,
        pub hammer: u16 = 0,
        pub defense: i32 = 0,
        pub heal_life: i32 = 0,
        pub heal_mana: i32 = 0,
        pub buff_id: Option<u16> = None,
        pub buff_time: u32 = 0,
        pub mana: u16 = 0,
        pub shoot: Option<u16> = None,
        pub shoot_speed: f32 = 0.0,
        pub value_copper: u64 = 0,
        pub rarity: i8 = 0,
        pub max_stack: u16 = 1,
        pub auto_reuse: bool = false,
        pub accessory: bool = false,
        pub consumable: bool = false,
        pub icon_vanilla_fallback: u16 = 0,
        pub texture: Option<String> = None,
    }
}

record! {
    pub struct ModRecipeDef {
        pub result: ItemRef,
        pub result_stack: u16 = 1,
        pub ingredients: Vec<(ItemRef, u16)>,
        pub station_tile: Option<u16> = None,
    }
}

record! {
    pub struct ModNpcDef {
        pub key: String,
        pub name: String = String::new(),
        pub life_max: i32 = 1,
        pub damage: i32 = 0,
        pub defense: i32 = 0,
        pub ai_style: u16 = 0,
        pub boss: bool = false,
        pub friendly: bool = false,
        pub value_copper: u64 = 0,
        pub sprite_vanilla_fallback: u16 = 0,
    }
}

record! {
    pub struct ModLootRule {
        pub npc_id: u16,
        pub item: ItemRef,
        pub chance: f32 = 1.0,
        pub min_stack: u16 = 1,
        pub max_stack: u16 = 1,
    }
}

record! {
    pub struct ModManifest {
        pub id: String,
        pub name: String = String::new(),
        pub version: String = String::new(),
        pub author: String = String::new(),
        pub description: String = String::new(),
        pub api_version: String = "1.0".into(),
        pub wasm_entry: Option<String> = None,
        pub dependencies: Vec<String> = Vec::new(),
        pub items: Vec<ModItemDef> = Vec::new(),
        pub recipes: Vec<ModRecipeDef> = Vec::new(),
        pub npcs: Vec<ModNpcDef> = Vec::new(),
        pub loot_rules: Vec<ModLootRule> = Vec::new(),
    }
}

impl ModManifest {
    pub fn from_json(input: &str) -> Result<Self> {
        let manifest = Self::read(&parse_json(input)?)?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn to_json(&self) -> String {
        to_json_pretty(&self.json())
    }

    pub fn validate(&self) -> Result<()> {
        if !valid_id(&self.id) || self.dependencies.iter().any(|id| !valid_id(id)) {
            return Err(ModFormatError("invalid mod or dependency id".into()));
        }
        if self
            .wasm_entry
            .as_deref()
            .is_some_and(|s| s == "mod.json" || !valid_path(s))
        {
            return Err(ModFormatError("invalid wasm_entry path".into()));
        }
        let mut keys = BTreeSet::new();
        for item in &self.items {
            if !valid_key(&item.key) || !keys.insert(&item.key) {
                return Err(ModFormatError(format!(
                    "invalid or duplicate item key {:?}",
                    item.key
                )));
            }
            if !matches!(
                item.damage_class.as_str(),
                "melee" | "ranged" | "magic" | "summon" | "none"
            ) || !item.knockback.is_finite()
                || !item.shoot_speed.is_finite()
                || item.max_stack == 0
                || item.texture.as_deref().is_some_and(|s| !valid_path(s))
            {
                return Err(ModFormatError(format!(
                    "invalid item definition {:?}",
                    item.key
                )));
            }
        }
        keys.clear();
        for npc in &self.npcs {
            if !valid_key(&npc.key) || !keys.insert(&npc.key) {
                return Err(ModFormatError(format!(
                    "invalid or duplicate NPC key {:?}",
                    npc.key
                )));
            }
        }
        for recipe in &self.recipes {
            recipe.result.validate()?;
            for (item, _) in &recipe.ingredients {
                item.validate()?;
            }
            if recipe.result_stack == 0 || recipe.ingredients.iter().any(|(_, count)| *count == 0) {
                return Err(ModFormatError("recipe stack must be positive".into()));
            }
        }
        for rule in &self.loot_rules {
            rule.item.validate()?;
            if !(0.0..=1.0).contains(&rule.chance)
                || rule.min_stack == 0
                || rule.min_stack > rule.max_stack
            {
                return Err(ModFormatError("invalid loot chance or stack range".into()));
            }
        }
        Ok(())
    }
}

pub const MOD_ITEM_ID_START: u16 = 10_000;
pub const MOD_NPC_ID_START: u16 = 2_000;
const _: () = assert!(MOD_ITEM_ID_START as usize >= tr_core::ITEM_COUNT);
const _: () = assert!(MOD_NPC_ID_START as usize >= tr_core::NPC_COUNT);

/// Dense tables preserve manifest order. The lookup maps never dictate IDs.
#[derive(Debug, Clone, Default)]
pub struct ModIdRegistry {
    items: Vec<(Arc<str>, ModItemDef)>,
    npcs: Vec<(Arc<str>, ModNpcDef)>,
    item_ids: BTreeMap<String, BTreeMap<String, u16>>,
    npc_ids: BTreeMap<String, BTreeMap<String, u16>>,
}

impl ModIdRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a whole mod or leave both ID spaces unchanged on failure.
    pub fn register(&mut self, manifest: &ModManifest) -> Result<()> {
        manifest.validate()?;
        let id = &manifest.id;
        if self.item_ids.contains_key(id) {
            return Err(ModFormatError(format!("duplicate mod id {id}")));
        }
        let capacity = usize::from(u16::MAX) + 1;
        if manifest.items.len() > capacity - usize::from(MOD_ITEM_ID_START) - self.items.len()
            || manifest.npcs.len() > capacity - usize::from(MOD_NPC_ID_START) - self.npcs.len()
        {
            return Err(ModFormatError("runtime ID space exhausted".into()));
        }
        let owner = Arc::<str>::from(id.as_str());
        let items = self.item_ids.entry(id.clone()).or_default();
        for item in &manifest.items {
            items.insert(
                item.key.clone(),
                MOD_ITEM_ID_START + self.items.len() as u16,
            );
            self.items.push((owner.clone(), item.clone()));
        }
        let npcs = self.npc_ids.entry(id.clone()).or_default();
        for npc in &manifest.npcs {
            npcs.insert(npc.key.clone(), MOD_NPC_ID_START + self.npcs.len() as u16);
            self.npcs.push((owner.clone(), npc.clone()));
        }
        Ok(())
    }

    pub fn resolve_item(&self, r: &ItemRef) -> Option<u16> {
        match r {
            ItemRef::Vanilla(id) => Some(*id),
            ItemRef::Modded { mod_id, key } => self.item_id(mod_id, key),
        }
    }

    pub fn item_id(&self, mod_id: &str, key: &str) -> Option<u16> {
        self.item_ids.get(mod_id)?.get(key).copied()
    }

    pub fn npc_id(&self, mod_id: &str, key: &str) -> Option<u16> {
        self.npc_ids.get(mod_id)?.get(key).copied()
    }

    pub fn item_def(&self, id: u16) -> Option<(&str, &ModItemDef)> {
        let (owner, def) = self
            .items
            .get(usize::from(id.checked_sub(MOD_ITEM_ID_START)?))?;
        Some((owner, def))
    }

    pub fn npc_def(&self, id: u16) -> Option<(&str, &ModNpcDef)> {
        let (owner, def) = self
            .npcs
            .get(usize::from(id.checked_sub(MOD_NPC_ID_START)?))?;
        Some((owner, def))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_escapes_unicode_and_nested_values() {
        let input = r#"{"z":[true,false,null,{},[]],"a\"":[{"text":"\n\t\"\\\/\b\f\r\u0000\u03A9\uD83D\uDE80雪"}]}"#;
        let value = parse_json(input).unwrap();
        let pretty = to_json_pretty(&value);
        assert!(pretty.starts_with("{\n  \"a\\\"\": ["));
        assert!(pretty.contains(r#"\n\t\"\\/\u0008\u000c\r\u0000Ω🚀雪"#));
        assert_eq!(parse_json(&pretty).unwrap(), value);
    }

    #[test]
    fn json_distinguishes_exact_integers_and_floats() {
        let value = parse_json(" \r\n[-123,18446744073709551615,1.0,-0.25e+2,1E-5]\t").unwrap();
        assert_eq!(
            value,
            JsonValue::Array(vec![
                JsonValue::Integer(-123),
                JsonValue::Integer(u64::MAX.into()),
                JsonValue::Number(1.0),
                JsonValue::Number(-25.0),
                JsonValue::Number(1e-5)
            ])
        );
        assert_eq!(parse_json(&to_json_pretty(&value)).unwrap(), value);
    }

    #[test]
    fn json_rejects_malformed_syntax_and_unpaired_surrogates() {
        for input in [
            "",
            "01",
            "-",
            "+2",
            "1.",
            ".5",
            "0x10",
            "1e",
            "1e+",
            "1e400",
            "true false",
            "nul",
            "[,]",
            "[0,]",
            "[1 2]",
            r#"{"a":1,}"#,
            r#"{"a":1,"a":2}"#,
            r#"{"a" 1}"#,
            "\"line\nfeed\"",
            r#""\q""#,
            r#""\雪""#,
            r#""\u123""#,
            r#""\ud800""#,
            r#""\udc00""#,
            r#""\ud800\u0061""#,
            r#""\uD80雪""#,
            r#""tail\"#,
        ] {
            assert!(parse_json(input).is_err(), "{input:?}");
        }
        let nested = format!("{}0{}", "[".repeat(1024), "]".repeat(1024));
        assert!(parse_json(&nested).is_err());
    }

    #[test]
    fn complete_manifest_round_trip() {
        let json = r#"{
            "id":"ore-pack","name":"Ore","author":"A","description":"Line\nTwo",
            "version":"2.3.4","api_version":"1.1","wasm_entry":"lib/main.wasm",
            "dependencies":["common"],
            "items":[{"key":"tool","name":"Tool","tooltip":"Go","damage":15,"damage_class":"melee",
              "crit":4,"use_time":11,"knockback":2.5,"pick":75,"axe":3,"hammer":5,"defense":2,
              "heal_life":1,"heal_mana":2,"buff_id":5,"buff_time":70000,"mana":2,
              "shoot":16,"shoot_speed":0.125,"value_copper":18446744073709551615,
              "rarity":-1,"max_stack":99,"auto_reuse":true,"accessory":true,"consumable":true,
              "icon_vanilla_fallback":75,"texture":"assets/tool.png"}],
            "recipes":[{"result":"ore-pack:tool","result_stack":3,"ingredients":[
              [75,2],["75",4],{"item":"common:bar","stack":6}],"station_tile":13}],
            "npcs":[{"key":"creature","name":"Creature","life_max":900,"damage":12,
              "defense":5,"ai_style":7,"boss":true,"friendly":false,"value_copper":44,
              "sprite_vanilla_fallback":1}],
            "loot_rules":[{"npc_id":4,"item":"ore-pack:tool","chance":0.125,"min_stack":2,"max_stack":5}]
        }"#;
        let m = ModManifest::from_json(json).unwrap();
        assert_eq!(m.items[0].value_copper, u64::MAX);
        assert_eq!(m.items[0].rarity, -1);
        assert_eq!(m.npcs[0].life_max, 900);
        assert_eq!(
            m.recipes[0].ingredients,
            vec![
                (ItemRef::Vanilla(75), 2),
                (ItemRef::Vanilla(75), 4),
                (
                    ItemRef::Modded {
                        mod_id: "common".into(),
                        key: "bar".into()
                    },
                    6
                ),
            ]
        );
        assert_eq!(m.loot_rules[0].item, m.recipes[0].result);
        assert_eq!(ModManifest::from_json(&m.to_json()).unwrap(), m);
    }

    #[test]
    fn minimal_manifest_defaults_and_identifier_rules() {
        let m = ModManifest::from_json(r#"{"id":"A_1-test","items":[{"key":"gem"}]}"#).unwrap();
        assert_eq!(m.api_version, "1.0");
        assert_eq!(m.items[0].damage_class, "none");
        assert_eq!(m.items[0].max_stack, 1);
        assert_eq!(m.wasm_entry, None);
        for id in ["", "a/b", "a:b", "é", "a b", ".."] {
            assert!(ModManifest::from_json(&format!(r#"{{"id":"{id}"}}"#)).is_err());
        }
        assert!(ModManifest::from_json("{}").is_err());
    }

    #[test]
    fn invalid_types_ranges_references_and_duplicates_fail() {
        for field in [
            r#""dependencies":["/bad"]"#,
            r#""items":[{"key":"x","pick":65536}]"#,
            r#""items":[{"key":"x","rarity":-129}]"#,
            r#""items":[{"key":"x","damage":1.5}]"#,
            r#""items":[{"key":"x","damage_class":"bad"}]"#,
            r#""items":[{"key":"x","knockback":1e80}]"#,
            r#""items":[{"key":"x","value_copper":-1}]"#,
            r#""items":[{"key":"x","buff_id":"3"}]"#,
            r#""items":[{"key":"x"},{"key":"x"}]"#,
            r#""npcs":[{"key":"x"},{"key":"x"}]"#,
            r#""recipes":[{"result":4,"ingredients":[[1,0]]}]"#,
            r#""loot_rules":[{"npc_id":1,"item":2,"chance":1.1}]"#,
            r#""loot_rules":[{"npc_id":1,"item":2,"min_stack":4,"max_stack":3}]"#,
            r#""wasm_entry":"../escape.wasm""#,
        ] {
            assert!(
                ModManifest::from_json(&format!(r#"{{"id":"ok",{field}}}"#)).is_err(),
                "{field}"
            );
        }
        for bad in ["65536", "-1", "1.5", "a:b:c", ":x", "x:", "a b:y", "key"] {
            assert!(bad.parse::<ItemRef>().is_err(), "{bad}");
        }
    }

    #[test]
    fn registry_preserves_mod_and_definition_order_in_both_directions() {
        let mut registry = ModIdRegistry::new();
        let mut m = ModManifest::from_json(
            r#"{"id":"z","items":[{"key":"two"},{"key":"one"}],"npcs":[{"key":"two"}]}"#,
        )
        .unwrap();
        registry.register(&m).unwrap();
        assert!(registry.register(&m).is_err());
        m.id = "a".into();
        registry.register(&m).unwrap();
        assert_eq!(registry.resolve_item(&ItemRef::Vanilla(75)), Some(75));
        assert_eq!(
            registry.resolve_item(&"a:one".parse().unwrap()),
            Some(10_003)
        );
        assert_eq!(registry.item_def(10_001), Some(("z", &m.items[1])));
        assert_eq!(registry.npc_id("a", "two"), Some(2_001));
        assert_eq!(registry.npc_def(2_001), Some(("a", &m.npcs[0])));
        assert_eq!(registry.item_id("z", "missing"), None);
        assert_eq!(registry.item_def(9_999), None);
        assert_eq!(registry.npc_def(1_999), None);
        assert_eq!(registry.npc_def(2_002), None);
    }

    #[test]
    fn exhausted_ids_never_wrap_or_partially_register() {
        let mut registry = ModIdRegistry::new();
        let mut m = ModManifest::from_json(r#"{"id":"full","items":[{"key":"last"}]}"#).unwrap();
        let last = usize::from(u16::MAX - MOD_ITEM_ID_START);
        registry
            .items
            .resize(last, (Arc::from(""), ModItemDef::default()));
        registry.register(&m).unwrap();
        assert_eq!(registry.item_id("full", "last"), Some(u16::MAX));
        m.id = "overflow".into();
        m.npcs.push(ModNpcDef {
            key: "unused".into(),
            ..Default::default()
        });
        assert!(registry.register(&m).is_err());
        assert!(registry.npc_def(MOD_NPC_ID_START).is_none());
        m.items.clear();
        registry.register(&m).unwrap();
        assert_eq!(
            registry.npc_id("overflow", "unused"),
            Some(MOD_NPC_ID_START)
        );
    }
}
