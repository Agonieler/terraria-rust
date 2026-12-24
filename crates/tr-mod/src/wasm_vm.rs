//! Bounded WebAssembly 1.0 interpreter. Decode and validate once, then run
//! immutable instructions with heap-backed guest frames (no native recursion).
#![forbid(unsafe_code)]

use std::{collections::HashMap, fmt};

const PAGE: usize = 65_536;
const MAX_PAGES: usize = 256;
const MAX_DEPTH: usize = 128;
const MAX_STACK: usize = 65_536;
const MAX_LOCALS: usize = 8192;
const MAX_ENTRIES: usize = 65_536;
const MAX_CODE: usize = 512 * 1024;
pub(crate) const DEFAULT_FUEL: u64 = 100_000;
const HEADER: &[u8] = b"\0asm\x01\0\0\0";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ValType {
    I32 = 0x7f,
    I64 = 0x7e,
    F32 = 0x7d,
    F64 = 0x7c,
}

impl ValType {
    fn decode(byte: u8) -> Result<Self, WasmError> {
        match byte {
            0x7f => Ok(Self::I32),
            0x7e => Ok(Self::I64),
            0x7d => Ok(Self::F32),
            0x7c => Ok(Self::F64),
            _ => Err(WasmError::TypeMismatch),
        }
    }
    fn zero(self) -> Val {
        match self {
            Self::I32 => Val::I32(0),
            Self::I64 => Val::I64(0),
            Self::F32 => Val::F32(0.),
            Self::F64 => Val::F64(0.),
        }
    }
}

impl Val {
    pub fn ty(self) -> ValType {
        match self {
            Self::I32(_) => ValType::I32,
            Self::I64(_) => ValType::I64,
            Self::F32(_) => ValType::F32,
            Self::F64(_) => ValType::F64,
        }
    }
    fn i32(self) -> Result<i32, WasmError> {
        if let Self::I32(i) = self {
            Ok(i)
        } else {
            Err(WasmError::TypeMismatch)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasmError {
    InvalidMagic,
    UnsupportedVersion,
    UnexpectedEof,
    InvalidSection(u8),
    InvalidOpcode(u8),
    TypeMismatch,
    StackUnderflow,
    OutOfBoundsMemory,
    DivisionByZero,
    Trap(String),
    FuelExhausted,
    UnknownExport(String),
    UnknownImport(String, String),
    CallDepthExceeded,
}

impl fmt::Display for WasmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for WasmError {}

use WasmError::{InvalidSection, OutOfBoundsMemory, StackUnderflow, TypeMismatch, UnexpectedEof};

fn trap(reason: &str) -> WasmError {
    WasmError::Trap(reason.into())
}

pub trait HostResolver {
    /// Hosts with a fixed ABI can reject unbound or mistyped imports before start.
    fn validate_import(
        &self,
        _module: &str,
        _name: &str,
        _params: &[ValType],
        _results: &[ValType],
    ) -> Result<(), WasmError> {
        Ok(())
    }

    fn call(
        &mut self,
        module: &str,
        name: &str,
        args: &[Val],
        memory: &mut [u8],
    ) -> Result<Vec<Val>, WasmError>;
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], WasmError> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(UnexpectedEof)?;
        self.0 = rest;
        Ok(taken)
    }
    fn byte(&mut self) -> Result<u8, WasmError> {
        Ok(self.take(1)?[0])
    }
    fn expect(&mut self, byte: u8, err: WasmError) -> Result<(), WasmError> {
        if self.byte()? == byte {
            Ok(())
        } else {
            Err(err)
        }
    }
    // Accumulate in a wider integer so unused high bits in the last byte
    // are checked, including the tenth byte of signed and unsigned i64s.
    fn leb(&mut self, bits: u32, signed: bool) -> Result<i128, WasmError> {
        let mut n = 0i128;
        for shift in (0..bits).step_by(7) {
            let b = self.byte()?;
            n |= i128::from(b & 127) << shift;
            if b & 128 == 0 {
                if signed && b & 64 != 0 {
                    n |= -1i128 << (shift + 7);
                }
                let bound = 1i128 << (bits - u32::from(signed));
                if n < bound && (!signed || n >= -bound) {
                    return Ok(n);
                }
                break;
            }
        }
        Err(trap("LEB128 overflow"))
    }
    fn unsigned(&mut self, bits: u32) -> Result<u64, WasmError> {
        Ok(self.leb(bits, false)? as u64)
    }
    fn u32(&mut self) -> Result<u32, WasmError> {
        Ok(self.unsigned(32)? as u32)
    }
    fn index(&mut self) -> Result<usize, WasmError> {
        Ok(self.u32()? as usize)
    }
    fn count(&mut self) -> Result<usize, WasmError> {
        let n = self.index()?;
        if n > MAX_ENTRIES {
            return Err(trap("too many entries"));
        }
        if n > self.0.len() {
            return Err(UnexpectedEof);
        }
        Ok(n)
    }
    fn bytes(&mut self) -> Result<&'a [u8], WasmError> {
        let len = self.index()?;
        self.take(len)
    }
    fn name(&mut self) -> Result<String, WasmError> {
        let b = self.bytes()?;
        if b.len() > 4096 {
            return Err(trap("name too long"));
        }
        std::str::from_utf8(b)
            .map(str::to_owned)
            .map_err(|_| trap("invalid UTF-8 name"))
    }
    fn types(&mut self, max: usize) -> Result<Vec<ValType>, WasmError> {
        let b = self.bytes()?;
        if b.len() > max {
            return Err(TypeMismatch);
        }
        b.iter().copied().map(ValType::decode).collect()
    }
    fn constant(&mut self, op: u8) -> Result<Val, WasmError> {
        Ok(match op {
            0x41 => Val::I32(self.leb(32, true)? as i32),
            0x42 => Val::I64(self.leb(64, true)? as i64),
            0x43 => Val::F32(f32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            0x44 => Val::F64(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            _ => return Err(WasmError::InvalidOpcode(op)),
        })
    }
    fn initializer(&mut self, ty: ValType) -> Result<Val, WasmError> {
        let op = self.byte()?;
        let v = self.constant(op)?;
        if ty != v.ty() {
            return Err(TypeMismatch);
        }
        self.expect(11, TypeMismatch)?;
        Ok(v)
    }
    fn offset(&mut self) -> Result<usize, WasmError> {
        self.expect(0, TypeMismatch)?;
        Ok(self.initializer(ValType::I32)?.i32()? as u32 as usize)
    }
    fn limits(&mut self, limit: usize) -> Result<(usize, usize), WasmError> {
        let flags = self.byte()?;
        let min = self.index()?;
        let max = match flags {
            0 => limit,
            1 => self.index()?,
            _ => return Err(TypeMismatch),
        };
        if min > max || max > limit {
            return Err(TypeMismatch);
        }
        Ok((min, max))
    }
}

#[derive(Debug, Default, PartialEq)]
struct Signature {
    params: Vec<ValType>,
    results: Vec<ValType>,
}

#[derive(Debug)]
struct Import {
    module: String,
    name: String,
}

#[derive(Debug, Default)]
struct Body {
    locals: Vec<ValType>,
    code: Vec<Op>,
}

#[derive(Debug, Default)]
pub struct Module {
    types: Vec<Signature>,
    imports: Vec<Import>,
    functions: Vec<usize>,
    bodies: Vec<Body>,
    memory: Option<(usize, usize)>,
    table: Option<Vec<Option<usize>>>,
    globals: Vec<(Val, bool)>,
    exports: HashMap<String, (u8, usize)>,
    start: Option<usize>,
    data: Vec<(usize, Vec<u8>)>,
}

impl Module {
    pub fn decode(bytes: &[u8]) -> Result<Self, WasmError> {
        if !bytes.starts_with(&HEADER[..4]) {
            return Err(WasmError::InvalidMagic);
        }
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(trap("module too large"));
        }
        let mut input = Reader(&bytes[4..]);
        if input.take(4)? != &HEADER[4..] {
            return Err(WasmError::UnsupportedVersion);
        }
        let mut m = Self::default();
        let mut last = 0;
        let mut budget = MAX_CODE;
        let mut validation_work = MAX_CODE * 8;
        while !input.0.is_empty() {
            let id = input.byte()?;
            if id > 11 || (id != 0 && id <= last) {
                return Err(InvalidSection(id));
            }
            let mut r = Reader(input.bytes()?);
            if id == 0 {
                continue;
            }
            last = id;
            let count = if id == 8 { 1 } else { r.count()? };
            for _ in 0..count {
                match id {
                    1 => {
                        r.expect(0x60, InvalidSection(id))?;
                        m.types.push(Signature {
                            params: r.types(1024)?,
                            results: r.types(1)?,
                        });
                    }
                    2 => {
                        let module = r.name()?;
                        let name = r.name()?;
                        match r.byte()? {
                            0 => {
                                m.add_function(r.index()?)?;
                                m.imports.push(Import { module, name });
                            }
                            // Imported memories are private zeroed allocations here.
                            2 => m.read_memory(&mut r, id)?,
                            _ => return Err(InvalidSection(id)),
                        }
                    }
                    3 => m.add_function(r.index()?)?,
                    4 => {
                        if m.table.is_some() {
                            return Err(InvalidSection(id));
                        }
                        r.expect(0x70, InvalidSection(id))?;
                        let (min, _) = r.limits(u32::MAX as usize)?;
                        if min > MAX_ENTRIES {
                            return Err(trap("table too large"));
                        }
                        m.table = Some(vec![None; min]);
                    }
                    5 => m.read_memory(&mut r, id)?,
                    6 => {
                        let ty = ValType::decode(r.byte()?)?;
                        let mutable = match r.byte()? {
                            0 => false,
                            1 => true,
                            _ => return Err(InvalidSection(id)),
                        };
                        m.globals.push((r.initializer(ty)?, mutable));
                    }
                    7 => {
                        let name = r.name()?;
                        let kind = r.byte()?;
                        let idx = r.index()?;
                        let len = match kind {
                            0 => m.functions.len(),
                            1 => usize::from(m.table.is_some()),
                            2 => usize::from(m.memory.is_some()),
                            3 => m.globals.len(),
                            _ => return Err(InvalidSection(id)),
                        };
                        if idx >= len || m.exports.insert(name, (kind, idx)).is_some() {
                            return Err(InvalidSection(id));
                        }
                    }
                    8 => {
                        let idx = r.index()?;
                        let sig = m.signature(idx)?;
                        if !sig.params.is_empty() || !sig.results.is_empty() {
                            return Err(TypeMismatch);
                        }
                        m.start = Some(idx);
                    }
                    9 => {
                        let offset = r.offset()?;
                        let len = r.count()?;
                        let table = m.table.as_mut().ok_or(InvalidSection(id))?;
                        let segment = table
                            .get_mut(offset..)
                            .and_then(|t| t.get_mut(..len))
                            .ok_or_else(|| trap("element out of bounds"))?;
                        for slot in segment {
                            let idx = r.index()?;
                            if idx >= m.functions.len() {
                                return Err(InvalidSection(id));
                            }
                            *slot = Some(idx);
                        }
                    }
                    10 => {
                        let idx = m.imports.len() + m.bodies.len();
                        let mut body = Reader(r.bytes()?);
                        let mut locals = Vec::new();
                        for _ in 0..body.count()? {
                            let n = body.index()?;
                            if n > MAX_LOCALS - locals.len() {
                                return Err(trap("too many locals"));
                            }
                            charge(&mut budget, n)?;
                            locals.resize(locals.len() + n, ValType::decode(body.byte()?)?);
                        }
                        let code = body.instructions(&mut budget)?;
                        m.validate(idx, &locals, &code, &mut validation_work)?;
                        m.bodies.push(Body { locals, code });
                    }
                    11 => {
                        if m.memory.is_none() {
                            return Err(InvalidSection(id));
                        }
                        m.data.push((r.offset()?, r.bytes()?.to_vec()));
                    }
                    _ => return Err(InvalidSection(id)),
                }
            }
            if !r.0.is_empty() {
                return Err(InvalidSection(id));
            }
        }
        if m.bodies.len() + m.imports.len() != m.functions.len() {
            return Err(InvalidSection(10));
        }
        Ok(m)
    }
    fn read_memory(&mut self, r: &mut Reader<'_>, id: u8) -> Result<(), WasmError> {
        if self.memory.is_some() {
            return Err(InvalidSection(id));
        }
        self.memory = Some(r.limits(65536)?);
        Ok(())
    }
    fn add_function(&mut self, ty: usize) -> Result<(), WasmError> {
        if ty >= self.types.len() {
            return Err(TypeMismatch);
        }
        self.functions.push(ty);
        Ok(())
    }
    fn signature(&self, index: usize) -> Result<&Signature, WasmError> {
        Ok(&self.types[*self.functions.get(index).ok_or(TypeMismatch)?])
    }
}

fn charge(budget: &mut usize, cost: usize) -> Result<(), WasmError> {
    *budget = budget
        .checked_sub(cost)
        .ok_or_else(|| trap("module complexity limit"))?;
    Ok(())
}

#[derive(Debug)]
enum Op {
    Simple(u8),
    Open {
        kind: u8,
        result: Option<ValType>,
        alternative: Option<usize>,
        end: usize,
    },
    Index(u8, usize),
    BranchTable(Vec<usize>),
    Memory(u8, u32),
    Const(Val),
}

impl Reader<'_> {
    fn op(&mut self, budget: &mut usize) -> Result<Op, WasmError> {
        charge(budget, 1)?;
        let op = self.byte()?;
        Ok(match op {
            2..=4 => {
                let result = match self.byte()? {
                    0x40 => None,
                    t => Some(ValType::decode(t)?),
                };
                Op::Open {
                    kind: op,
                    result,
                    alternative: None,
                    end: 0,
                }
            }
            12 | 13 | 16 | 0x20..=0x24 => Op::Index(op, self.index()?),
            14 => {
                let count = self.count()?;
                charge(budget, count)?;
                let mut labels = Vec::with_capacity(count + 1);
                for _ in 0..=count {
                    labels.push(self.index()?);
                }
                Op::BranchTable(labels)
            }
            17 => {
                let ty = self.index()?;
                self.expect(0, TypeMismatch)?;
                Op::Index(op, ty)
            }
            0x28..=0x3e => {
                let (_, width) = mem_type(op);
                if self.u32()? > width.trailing_zeros() {
                    return Err(TypeMismatch);
                }
                Op::Memory(op, self.u32()?)
            }
            0x3f | 0x40 => {
                self.expect(0, TypeMismatch)?;
                Op::Simple(op)
            }
            0x41..=0x44 => Op::Const(self.constant(op)?),
            0 | 1 | 5 | 11 | 15 | 26 | 27 | 0x45..=0xbf => Op::Simple(op),
            _ => return Err(WasmError::InvalidOpcode(op)),
        })
    }
    fn instructions(&mut self, budget: &mut usize) -> Result<Vec<Op>, WasmError> {
        let mut open: Vec<usize> = Vec::new();
        let mut code: Vec<Op> = Vec::new();
        while !self.0.is_empty() {
            let pc = code.len();
            let op = self.op(budget)?;
            match op {
                Op::Open { .. } => open.push(pc),
                Op::Simple(5) => {
                    let idx = *open.last().ok_or(TypeMismatch)?;
                    match &mut code[idx] {
                        Op::Open {
                            kind: 4,
                            alternative,
                            ..
                        } if alternative.is_none() => *alternative = Some(pc),
                        _ => return Err(TypeMismatch),
                    }
                }
                Op::Simple(11) => {
                    if let Some(idx) = open.pop() {
                        if let Op::Open { end, .. } = &mut code[idx] {
                            *end = pc;
                        }
                    } else {
                        if !self.0.is_empty() {
                            return Err(InvalidSection(10));
                        }
                        code.push(op);
                        return Ok(code);
                    }
                }
                _ => {}
            }
            code.push(op);
        }
        Err(UnexpectedEof)
    }
}

fn mem_type(op: u8) -> (ValType, usize) {
    use ValType::*;
    match op {
        0x28 | 0x36 => (I32, 4),
        0x29 | 0x37 => (I64, 8),
        0x2a | 0x38 => (F32, 4),
        0x2b | 0x39 => (F64, 8),
        0x2c | 0x2d | 0x3a => (I32, 1),
        0x2e | 0x2f | 0x3b => (I32, 2),
        0x30 | 0x31 | 0x3c => (I64, 1),
        0x32 | 0x33 | 0x3d => (I64, 2),
        _ => (I64, 4),
    }
}

// (input type, binary, output type)
fn numeric_type(op: u8) -> (ValType, bool, ValType) {
    use ValType::*;
    match op {
        0x45 => (I32, false, I32),
        0x46..=0x4f => (I32, true, I32),
        0x50 => (I64, false, I32),
        0x51..=0x5a => (I64, true, I32),
        0x5b..=0x60 => (F32, true, I32),
        0x61..=0x66 => (F64, true, I32),
        0x67..=0x78 => (I32, op >= 0x6a, I32),
        0x79..=0x8a => (I64, op >= 0x7c, I64),
        0x8b..=0x98 => (F32, op >= 0x92, F32),
        0x99..=0xa6 => (F64, op >= 0xa0, F64),
        0xa7 => (I64, false, I32),
        0xa8 | 0xa9 | 0xbc => (F32, false, I32),
        0xaa | 0xab => (F64, false, I32),
        0xac | 0xad => (I32, false, I64),
        0xae | 0xaf => (F32, false, I64),
        0xb0 | 0xb1 | 0xbd => (F64, false, I64),
        0xb2 | 0xb3 | 0xbe => (I32, false, F32),
        0xb4 | 0xb5 => (I64, false, F32),
        0xb6 => (F64, false, F32),
        0xb7 | 0xb8 => (I32, false, F64),
        0xb9 | 0xba | 0xbf => (I64, false, F64),
        0xbb => (F32, false, F64),
        _ => unreachable!(),
    }
}

struct Scope {
    base: usize,
    result: Option<ValType>,
    kind: u8,
    dead: bool,
}

impl Scope {
    fn label(&self) -> Option<ValType> {
        if self.kind == 3 { None } else { self.result }
    }
}

// None denotes a polymorphic stack value following an unconditional branch.
#[derive(Default)]
struct Types {
    values: Vec<Option<ValType>>,
    scopes: Vec<Scope>,
}
impl Types {
    fn pop(&mut self, expected: Option<ValType>) -> Result<Option<ValType>, WasmError> {
        let scope = self.scopes.last().ok_or(TypeMismatch)?;
        if self.values.len() == scope.base {
            return if scope.dead {
                Ok(expected)
            } else {
                Err(StackUnderflow)
            };
        }
        let actual = self.values.pop().ok_or(StackUnderflow)?;
        if actual.is_some() && expected.is_some() && actual != expected {
            return Err(TypeMismatch);
        }
        Ok(actual.or(expected))
    }
    fn take(&mut self, ty: ValType) -> Result<(), WasmError> {
        self.pop(Some(ty))?;
        Ok(())
    }
    fn push(&mut self, ty: ValType) {
        self.values.push(Some(ty));
    }
    fn branch(&mut self) {
        let scope = self.scopes.last_mut().unwrap();
        self.values.truncate(scope.base);
        scope.dead = true;
    }
    fn label(&self, depth: usize) -> Result<Option<ValType>, WasmError> {
        let index = self
            .scopes
            .len()
            .checked_sub(depth + 1)
            .ok_or(TypeMismatch)?;
        Ok(self.scopes[index].label())
    }
    fn close(&mut self, alternative: bool) -> Result<(), WasmError> {
        let scope = self.scopes.pop().ok_or(TypeMismatch)?;
        if let Some(ty) = scope.result {
            if !alternative && scope.kind == 4 {
                return Err(TypeMismatch);
            }
            if self.values.len() > scope.base {
                if self.values.pop().flatten().is_some_and(|v| v != ty) {
                    return Err(TypeMismatch);
                }
            } else if !scope.dead {
                return Err(StackUnderflow);
            }
        }
        if self.values.len() != scope.base {
            return Err(TypeMismatch);
        }
        if alternative {
            self.scopes.push(Scope {
                kind: 5,
                dead: false,
                ..scope
            });
        } else if let Some(ty) = scope.result {
            self.push(ty);
        }
        Ok(())
    }
}

impl Module {
    fn validate(
        &self,
        idx: usize,
        locals: &[ValType],
        code: &[Op],
        work: &mut usize,
    ) -> Result<(), WasmError> {
        use ValType::I32;
        let sig = self.signature(idx)?;
        let result = sig.results.first().copied();
        let mut s = Types::default();
        s.scopes.push(Scope {
            kind: 0,
            base: 0,
            result,
            dead: false,
        });
        for op in code {
            match *op {
                Op::Open { kind, result, .. } => {
                    if kind == 4 {
                        s.take(I32)?;
                    }
                    s.scopes.push(Scope {
                        kind,
                        result,
                        base: s.values.len(),
                        dead: false,
                    });
                }
                Op::Simple(0) => s.branch(),
                Op::Simple(1) => {}
                Op::Simple(5) => s.close(true)?,
                Op::Simple(11) => s.close(false)?,
                Op::Index(kind @ (12 | 13), depth) => {
                    if kind == 13 {
                        s.take(I32)?;
                    }
                    if let Some(ty) = s.label(depth)? {
                        s.take(ty)?;
                        s.push(ty);
                    }
                    if kind == 12 {
                        s.branch();
                    }
                }
                Op::BranchTable(ref labels) => {
                    s.take(I32)?;
                    let ty = s.label(labels[0])?;
                    for &depth in &labels[1..] {
                        if s.label(depth)? != ty {
                            return Err(TypeMismatch);
                        }
                    }
                    if let Some(ty) = ty {
                        s.take(ty)?;
                    }
                    s.branch();
                }
                Op::Simple(15) => {
                    if let Some(ty) = result {
                        s.take(ty)?;
                    }
                    s.branch();
                }
                Op::Index(kind @ (16 | 17), i) => {
                    let callee = if kind == 16 {
                        self.signature(i)?
                    } else {
                        if self.table.is_none() {
                            return Err(TypeMismatch);
                        }
                        s.take(I32)?;
                        self.types.get(i).ok_or(TypeMismatch)?
                    };
                    charge(work, callee.params.len())?;
                    for &ty in callee.params.iter().rev() {
                        s.take(ty)?;
                    }
                    for &ty in &callee.results {
                        s.push(ty);
                    }
                }
                Op::Simple(26) => {
                    s.pop(None)?;
                }
                Op::Simple(27) => {
                    s.take(I32)?;
                    let a = s.pop(None)?;
                    let b = s.pop(a)?;
                    s.values.push(b);
                }
                Op::Index(kind @ 0x20..=0x22, i) => {
                    let ty = if i < sig.params.len() {
                        sig.params[i]
                    } else {
                        *locals.get(i - sig.params.len()).ok_or(TypeMismatch)?
                    };
                    if kind != 0x20 {
                        s.take(ty)?;
                    }
                    if kind != 0x21 {
                        s.push(ty);
                    }
                }
                Op::Index(kind, i) => {
                    let &(v, mutable) = self.globals.get(i).ok_or(TypeMismatch)?;
                    if kind == 0x23 {
                        s.push(v.ty());
                    } else if mutable {
                        s.take(v.ty())?;
                    } else {
                        return Err(TypeMismatch);
                    }
                }
                Op::Memory(op, _) => {
                    if self.memory.is_none() {
                        return Err(TypeMismatch);
                    }
                    let (ty, _) = mem_type(op);
                    if op >= 0x36 {
                        s.take(ty)?;
                    }
                    s.take(I32)?;
                    if op < 0x36 {
                        s.push(ty);
                    }
                }
                Op::Simple(kind @ (0x3f | 0x40)) => {
                    if self.memory.is_none() {
                        return Err(TypeMismatch);
                    }
                    if kind == 0x40 {
                        s.take(I32)?;
                    }
                    s.push(I32);
                }
                Op::Const(v) => s.push(v.ty()),
                Op::Simple(op) => {
                    let (input, binary, output) = numeric_type(op);
                    s.take(input)?;
                    if binary {
                        s.take(input)?;
                    }
                    s.push(output);
                }
            }
            if s.values.len() > MAX_STACK || s.scopes.len() > MAX_STACK {
                return Err(trap("stack limit"));
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Instance {
    module: Module,
    memory: Vec<u8>,
    fuel: u64,
}

fn checked_slice(bytes: &mut [u8], start: usize, len: usize) -> Result<&mut [u8], WasmError> {
    bytes
        .get_mut(start..)
        .and_then(|b| b.get_mut(..len))
        .ok_or(OutOfBoundsMemory)
}

impl Instance {
    pub fn instantiate(module: Module, host: &mut dyn HostResolver) -> Result<Self, WasmError> {
        Self::with_fuel(module, host, DEFAULT_FUEL)
    }
    pub(crate) fn with_fuel(
        mut module: Module,
        host: &mut dyn HostResolver,
        fuel: u64,
    ) -> Result<Self, WasmError> {
        for (i, import) in module.imports.iter().enumerate() {
            let sig = module.signature(i)?;
            host.validate_import(&import.module, &import.name, &sig.params, &sig.results)?;
        }
        let pages = module.memory.unwrap_or_default().0;
        if pages > MAX_PAGES {
            return Err(OutOfBoundsMemory);
        }
        let mut memory = Vec::new();
        memory
            .try_reserve_exact(pages * PAGE)
            .map_err(|_| OutOfBoundsMemory)?;
        memory.resize(pages * PAGE, 0);
        for (offset, data) in std::mem::take(&mut module.data) {
            checked_slice(&mut memory, offset, data.len())?.copy_from_slice(&data);
        }
        let mut vm = Self {
            module,
            memory,
            fuel,
        };
        if let Some(i) = vm.module.start {
            vm.invoke(i, &[], host)?;
        }
        Ok(vm)
    }
    pub fn set_fuel(&mut self, fuel: u64) {
        self.fuel = fuel;
    }
    pub fn remaining_fuel(&self) -> u64 {
        self.fuel
    }
    pub fn memory(&self) -> &[u8] {
        &self.memory
    }
    pub fn memory_mut(&mut self) -> &mut [u8] {
        &mut self.memory
    }
    pub fn write_bytes(&mut self, offset: usize, data: &[u8]) -> Result<(), WasmError> {
        checked_slice(&mut self.memory, offset, data.len())?.copy_from_slice(data);
        Ok(())
    }
    pub fn has_export(&self, name: &str) -> bool {
        matches!(self.module.exports.get(name), Some((0, _)))
    }
    pub fn call(
        &mut self,
        export_name: &str,
        args: &[Val],
        host: &mut dyn HostResolver,
    ) -> Result<Vec<Val>, WasmError> {
        let Some(&(0, idx)) = self.module.exports.get(export_name) else {
            return Err(WasmError::UnknownExport(export_name.into()));
        };
        self.invoke(idx, args, host)
    }

    fn invoke(
        &mut self,
        idx: usize,
        args: &[Val],
        host: &mut dyn HostResolver,
    ) -> Result<Vec<Val>, WasmError> {
        let sig = self.module.signature(idx)?;
        if args.iter().map(|v| v.ty()).ne(sig.params.iter().copied()) {
            return Err(TypeMismatch);
        }
        let mut run = Execution {
            values: args.to_vec(),
            ..Execution::default()
        };
        if idx < self.module.imports.len() {
            consume(&mut self.fuel, 1)?;
        }
        run.enter(&self.module, idx, host, &mut self.memory, &mut self.fuel)?;
        while let Some(frame) = run.frames.last_mut() {
            consume(&mut self.fuel, 1)?;
            let body = &self.module.bodies[frame.body];
            let op = &body.code[frame.pc];
            frame.pc += 1;
            let stack = &mut run.values;
            match *op {
                Op::Simple(0) => return Err(trap("unreachable")),
                Op::Simple(1) => {}
                Op::Open {
                    kind,
                    result,
                    alternative,
                    end,
                } => {
                    let skip = kind == 4 && pop(stack)?.i32()? == 0;
                    if run.labels.len() >= MAX_STACK {
                        return Err(trap("control stack limit"));
                    }
                    run.labels.push(Label {
                        base: stack.len(),
                        repeat: (kind == 3).then_some(frame.pc),
                        end,
                        result: result.is_some(),
                    });
                    if skip {
                        frame.pc = alternative.map_or(end, |pc| pc + 1);
                    }
                }
                Op::Simple(5) => frame.pc = run.labels.last().ok_or(TypeMismatch)?.end,
                Op::Simple(11) => {
                    if run.labels.len() == frame.labels {
                        run.leave()?;
                    } else {
                        run.labels.pop();
                    }
                }
                Op::Simple(15) => run.leave()?,
                Op::Index(kind @ (12 | 13), depth) => {
                    if kind == 12 || pop(stack)?.i32()? != 0 {
                        run.jump(depth)?;
                    }
                }
                Op::BranchTable(ref labels) => {
                    let i = pop(stack)?.i32()? as u32 as usize;
                    run.jump(labels[i.min(labels.len() - 1)])?;
                }
                Op::Index(kind @ (16 | 17), i) => {
                    let callee = if kind == 16 {
                        i
                    } else {
                        let slot = pop(stack)?.i32()? as u32 as usize;
                        let func = self
                            .module
                            .table
                            .as_ref()
                            .and_then(|t| t.get(slot))
                            .copied()
                            .flatten()
                            .ok_or_else(|| trap("undefined table element"))?;
                        if self.module.signature(func)? != &self.module.types[i] {
                            return Err(TypeMismatch);
                        }
                        func
                    };
                    run.enter(&self.module, callee, host, &mut self.memory, &mut self.fuel)?;
                }
                Op::Simple(26) => {
                    pop(stack)?;
                }
                Op::Simple(27) => {
                    let cond = pop(stack)?.i32()?;
                    let b = pop(stack)?;
                    let a = pop(stack)?;
                    stack.push(if cond != 0 { a } else { b });
                }
                Op::Index(0x20, i) => stack.push(stack[frame.base + i]),
                Op::Index(0x21, i) => stack[frame.base + i] = pop(stack)?,
                Op::Index(0x22, i) => {
                    stack[frame.base + i] = *stack.last().ok_or(StackUnderflow)?
                }
                Op::Index(0x23, i) => stack.push(self.module.globals[i].0),
                Op::Index(0x24, i) => self.module.globals[i].0 = pop(stack)?,
                Op::Index(kind, _) => return Err(WasmError::InvalidOpcode(kind)),
                Op::Memory(op, offset) => memory_op(stack, &mut self.memory, op, offset)?,
                Op::Simple(0x3f) => stack.push(Val::I32((self.memory.len() / PAGE) as i32)),
                Op::Simple(0x40) => {
                    let delta = pop(stack)?.i32()? as u32 as usize;
                    let pages = self.memory.len() / PAGE;
                    let limit = self.module.memory.unwrap_or_default().1.min(MAX_PAGES);
                    let result = if delta <= limit - pages
                        && self.memory.try_reserve_exact(delta * PAGE).is_ok()
                    {
                        self.memory.resize((pages + delta) * PAGE, 0);
                        pages as i32
                    } else {
                        -1
                    };
                    stack.push(Val::I32(result));
                }
                Op::Const(v) => stack.push(v),
                Op::Simple(op) => numeric(stack, op)?,
            }
            if run.values.len() > MAX_STACK {
                return Err(trap("value stack limit"));
            }
        }
        Ok(run.values)
    }
}

fn consume(fuel: &mut u64, cost: u64) -> Result<(), WasmError> {
    if *fuel < cost {
        *fuel = 0;
        return Err(WasmError::FuelExhausted);
    }
    *fuel -= cost;
    Ok(())
}

struct Frame {
    body: usize,
    pc: usize,
    base: usize,
    labels: usize,
    result: bool,
}
struct Label {
    base: usize,
    repeat: Option<usize>,
    end: usize,
    result: bool,
}

#[derive(Default)]
struct Execution {
    frames: Vec<Frame>,
    labels: Vec<Label>,
    values: Vec<Val>,
}

impl Execution {
    fn enter(
        &mut self,
        module: &Module,
        idx: usize,
        host: &mut dyn HostResolver,
        memory: &mut [u8],
        fuel: &mut u64,
    ) -> Result<(), WasmError> {
        if self.frames.len() >= MAX_DEPTH {
            return Err(WasmError::CallDepthExceeded);
        }
        let sig = module.signature(idx)?;
        let base = self
            .values
            .len()
            .checked_sub(sig.params.len())
            .ok_or(StackUnderflow)?;
        if let Some(import) = module.imports.get(idx) {
            let result = host.call(&import.module, &import.name, &self.values[base..], memory)?;
            if result
                .iter()
                .map(|v| v.ty())
                .ne(sig.results.iter().copied())
            {
                return Err(TypeMismatch);
            }
            self.values.truncate(base);
            self.values.extend(result);
        } else {
            let body = idx - module.imports.len();
            let locals = &module.bodies[body].locals;
            if self.values.len() + locals.len() > MAX_STACK {
                return Err(trap("local stack limit"));
            }
            // Limit repeated calls to functions that clear large local arrays.
            consume(fuel, (locals.len() / 32) as u64)?;
            self.values.extend(locals.iter().map(|ty| ty.zero()));
            self.frames.push(Frame {
                body,
                pc: 0,
                base,
                labels: self.labels.len(),
                result: !sig.results.is_empty(),
            });
        }
        Ok(())
    }
    fn leave(&mut self) -> Result<(), WasmError> {
        let frame = self.frames.pop().ok_or(StackUnderflow)?;
        self.labels.truncate(frame.labels);
        unwind(&mut self.values, frame.base, frame.result)
    }
    fn jump(&mut self, depth: usize) -> Result<(), WasmError> {
        let frame = self.frames.last_mut().ok_or(StackUnderflow)?;
        if depth == self.labels.len() - frame.labels {
            return self.leave();
        }
        let idx = self.labels.len() - depth - 1;
        let label = &self.labels[idx];
        unwind(
            &mut self.values,
            label.base,
            label.result && label.repeat.is_none(),
        )?;
        if let Some(pc) = label.repeat {
            frame.pc = pc;
            self.labels.truncate(idx + 1);
        } else {
            frame.pc = label.end + 1;
            self.labels.truncate(idx);
        }
        Ok(())
    }
}

fn pop(stack: &mut Vec<Val>) -> Result<Val, WasmError> {
    stack.pop().ok_or(StackUnderflow)
}
fn unwind(stack: &mut Vec<Val>, base: usize, keep: bool) -> Result<(), WasmError> {
    let result = if keep { Some(pop(stack)?) } else { None };
    stack.truncate(base);
    stack.extend(result);
    Ok(())
}

fn memory_op(
    stack: &mut Vec<Val>,
    memory: &mut [u8],
    op: u8,
    offset: u32,
) -> Result<(), WasmError> {
    use Val::*;
    let (ty, width) = mem_type(op);
    let store = if op >= 0x36 { Some(pop(stack)?) } else { None };
    let start = (pop(stack)?.i32()? as u32 as usize)
        .checked_add(offset as usize)
        .ok_or(OutOfBoundsMemory)?;
    let bytes = checked_slice(memory, start, width)?;
    if let Some(v) = store {
        let bits = match v {
            I32(i) => i as u32 as u64,
            I64(i) => i as u64,
            F32(f) => f.to_bits() as u64,
            F64(f) => f.to_bits(),
        };
        bytes.copy_from_slice(&bits.to_le_bytes()[..width]);
    } else {
        let signed = matches!(op, 0x2c | 0x2e | 0x30 | 0x32 | 0x34);
        let mut raw = if signed && bytes[width - 1] & 128 != 0 {
            [255; 8]
        } else {
            [0; 8]
        };
        raw[..width].copy_from_slice(bytes);
        let bits = u64::from_le_bytes(raw);
        stack.push(match ty {
            ValType::I32 => I32(bits as i32),
            ValType::I64 => I64(bits as i64),
            ValType::F32 => F32(f32::from_bits(bits as u32)),
            ValType::F64 => F64(f64::from_bits(bits)),
        });
    }
    Ok(())
}

// Truncate before the range test: e.g. -0.75 is valid for an unsigned target.
fn truncate(f: f64, bits: i32, signed: bool) -> Result<i64, WasmError> {
    let n = f.trunc();
    let bound = 2f64.powi(bits - i32::from(signed));
    let low = if signed { -bound } else { 0. };
    if !(low..bound).contains(&n) {
        return Err(trap("invalid float to integer conversion"));
    }
    Ok(if signed { n as i64 } else { n as u64 as i64 })
}

fn numeric(stack: &mut Vec<Val>, op: u8) -> Result<(), WasmError> {
    use Val::*;
    let (_, binary, _) = numeric_type(op);
    let rhs = pop(stack)?;
    let lhs = if binary { pop(stack)? } else { rhs };
    macro_rules! compare {
        ($a:expr,$b:expr,$code:expr) => {
            I32(i32::from(match $code {
                0 => $a == $b,
                1 => $a != $b,
                2 => $a < $b,
                3 => $a > $b,
                4 => $a <= $b,
                _ => $a >= $b,
            }))
        };
    }
    macro_rules! integer {
        ($a:ident,$b:ident,$unsigned:ty,$base:literal,$cmp:literal,$kind:ident) => {{
            let (x, y) = ($a as $unsigned, $b as $unsigned);
            if op < $base {
                let c = op - $cmp;
                match c {
                    0 => I32(i32::from($a == 0)),
                    1 | 2 => compare!($a, $b, c - 1),
                    3 | 5 | 7 | 9 => compare!($a, $b, c.div_ceil(2)),
                    _ => compare!(x, y, c / 2),
                }
            } else {
                let n = $b as u32;
                $kind(match op - $base {
                    0 => $a.leading_zeros() as _,
                    1 => $a.trailing_zeros() as _,
                    2 => $a.count_ones() as _,
                    3 => $a.wrapping_add($b),
                    4 => $a.wrapping_sub($b),
                    5 => $a.wrapping_mul($b),
                    6..=9 if $b == 0 => return Err(WasmError::DivisionByZero),
                    6 => $a.checked_div($b).ok_or_else(|| trap("integer overflow"))?,
                    7 => (x / y) as _,
                    8 => $a.wrapping_rem($b),
                    9 => (x % y) as _,
                    10 => $a & $b,
                    11 => $a | $b,
                    12 => $a ^ $b,
                    13 => $a.wrapping_shl(n),
                    14 => $a.wrapping_shr(n),
                    15 => x.wrapping_shr(n) as _,
                    16 => $a.rotate_left(n),
                    _ => $a.rotate_right(n),
                })
            }
        }};
    }
    macro_rules! float {
        ($a:ident,$b:ident,$base:literal,$kind:ident) => {{
            $kind(match op - $base {
                0 => $a.abs(),
                1 => -$a,
                2 => $a.ceil(),
                3 => $a.floor(),
                4 => $a.trunc(),
                5 => $a.round_ties_even(),
                6 => $a.sqrt(),
                7 => $a + $b,
                8 => $a - $b,
                9 => $a * $b,
                10 => $a / $b,
                11 | 12 if $a.is_nan() || $b.is_nan() => $a + $b,
                11 if $a == $b && $a.is_sign_negative() => $a,
                12 if $a == $b && $a.is_sign_positive() => $a,
                11 if $a == $b => $b,
                12 if $a == $b => $b,
                11 => $a.min($b),
                12 => $a.max($b),
                _ => $a.copysign($b),
            })
        }};
    }
    let value = match (op, lhs, rhs) {
        (0x45..=0x4f | 0x67..=0x78, I32(a), I32(b)) => integer!(a, b, u32, 0x67, 0x45, I32),
        (0x50..=0x5a | 0x79..=0x8a, I64(a), I64(b)) => integer!(a, b, u64, 0x79, 0x50, I64),
        (0x5b..=0x60, F32(a), F32(b)) => compare!(a, b, op - 0x5b),
        (0x61..=0x66, F64(a), F64(b)) => compare!(a, b, op - 0x61),
        (0x8b..=0x98, F32(a), F32(b)) => float!(a, b, 0x8b, F32),
        (0x99..=0xa6, F64(a), F64(b)) => float!(a, b, 0x99, F64),
        (0xa7, I64(a), _) => I32(a as i32),
        (0xa8 | 0xa9, F32(a), _) => I32(truncate(a as f64, 32, op == 0xa8)? as i32),
        (0xaa | 0xab, F64(a), _) => I32(truncate(a, 32, op == 0xaa)? as i32),
        (0xac, I32(a), _) => I64(a as i64),
        (0xad, I32(a), _) => I64(a as u32 as i64),
        (0xae | 0xaf, F32(a), _) => I64(truncate(a as f64, 64, op == 0xae)?),
        (0xb0 | 0xb1, F64(a), _) => I64(truncate(a, 64, op == 0xb0)?),
        (0xb2, I32(a), _) => F32(a as f32),
        (0xb3, I32(a), _) => F32(a as u32 as f32),
        (0xb4, I64(a), _) => F32(a as f32),
        (0xb5, I64(a), _) => F32(a as u64 as f32),
        (0xb6, F64(a), _) => F32(a as f32),
        (0xb7, I32(a), _) => F64(a as f64),
        (0xb8, I32(a), _) => F64(a as u32 as f64),
        (0xb9, I64(a), _) => F64(a as f64),
        (0xba, I64(a), _) => F64(a as u64 as f64),
        (0xbb, F32(a), _) => F64(a as f64),
        (0xbc, F32(a), _) => I32(a.to_bits() as i32),
        (0xbd, F64(a), _) => I64(a.to_bits() as i64),
        (0xbe, I32(a), _) => F32(f32::from_bits(a as u32)),
        (0xbf, I64(a), _) => F64(f64::from_bits(a as u64)),
        _ => return Err(TypeMismatch),
    };
    stack.push(value);
    Ok(())
}

fn unsigned(out: &mut Vec<u8>, mut n: u32) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
fn signed(out: &mut Vec<u8>, mut n: i64) {
    loop {
        let byte = n as u8 & 127;
        n >>= 7;
        if (n == 0 && byte & 64 == 0) || (n == -1 && byte & 64 != 0) {
            out.push(byte);
            break;
        }
        out.push(byte | 128);
    }
}
fn bytes(out: &mut Vec<u8>, data: &[u8]) {
    unsigned(out, data.len() as u32);
    out.extend_from_slice(data);
}
fn emit_const(out: &mut Vec<u8>, v: Val) {
    match v {
        Val::I32(i) => {
            out.push(0x41);
            signed(out, i as i64);
        }
        Val::I64(i) => {
            out.push(0x42);
            signed(out, i);
        }
        Val::F32(f) => {
            out.push(0x43);
            out.extend(f.to_le_bytes());
        }
        Val::F64(f) => {
            out.push(0x44);
            out.extend(f.to_le_bytes());
        }
    }
}

/// Accept complete expressions and bodies missing the final function end.
/// Inspect instructions, since even the immediate of i32.const can end in 0x0b.
fn terminated(body: &[u8]) -> Vec<u8> {
    let mut r = Reader(body);
    let mut budget = MAX_CODE;
    let mut depth = 0;
    while !r.0.is_empty() {
        match r.op(&mut budget) {
            Ok(Op::Open { .. }) => depth += 1,
            Ok(Op::Simple(11)) if depth == 0 => return body.to_vec(),
            Ok(Op::Simple(11)) => depth -= 1,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let mut out = body.to_vec();
    out.push(11);
    out
}

#[derive(Default, Debug, Clone)]
pub struct CodeBuilder(Vec<u8>);

macro_rules! plain_ops {
    ($($name:ident=$op:literal),* $(,)?)=>{
        $(pub fn $name(&mut self)->&mut Self{ self.op($op) })*
    }
}
macro_rules! index_ops {
    ($($name:ident=$op:literal),* $(,)?)=>{
        $(pub fn $name(&mut self,index:u32)->&mut Self{ self.op($op);unsigned(&mut self.0,index);self })*
    }
}

impl CodeBuilder {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn op(&mut self, op: u8) -> &mut Self {
        self.0.push(op);
        self
    }
    pub fn raw(&mut self, data: &[u8]) -> &mut Self {
        self.0.extend_from_slice(data);
        self
    }
    pub fn i32_const(&mut self, n: i32) -> &mut Self {
        emit_const(&mut self.0, Val::I32(n));
        self
    }
    pub fn i64_const(&mut self, n: i64) -> &mut Self {
        emit_const(&mut self.0, Val::I64(n));
        self
    }
    pub fn f32_const(&mut self, n: f32) -> &mut Self {
        emit_const(&mut self.0, Val::F32(n));
        self
    }
    pub fn f64_const(&mut self, n: f64) -> &mut Self {
        emit_const(&mut self.0, Val::F64(n));
        self
    }
    pub fn if_void(&mut self) -> &mut Self {
        self.op(4).op(0x40)
    }
    pub fn block(&mut self) -> &mut Self {
        self.op(2).op(0x40)
    }
    pub fn loop_(&mut self) -> &mut Self {
        self.op(3).op(0x40)
    }
    plain_ops!(
        else_ = 5,
        end = 11,
        return_ = 15,
        drop_ = 26,
        select = 27,
        i32_eqz = 0x45,
        i32_eq = 0x46,
        i32_ne = 0x47,
        i32_lt_s = 0x48,
        i32_gt_s = 0x4a,
        i32_le_s = 0x4c,
        i32_ge_s = 0x4e,
        i32_add = 0x6a,
        i32_sub = 0x6b,
        i32_mul = 0x6c,
        i32_div_s = 0x6d,
        i32_rem_s = 0x6f,
        i32_and = 0x71,
        i32_or = 0x72,
        i32_xor = 0x73,
        i32_wrap_i64 = 0xa7
    );
    index_ops!(
        br = 12,
        br_if = 13,
        call = 16,
        local_get = 0x20,
        local_set = 0x21,
        local_tee = 0x22,
        global_get = 0x23,
        global_set = 0x24
    );
    pub fn finish(&self) -> Vec<u8> {
        terminated(&self.0)
    }
}
impl AsRef<[u8]> for CodeBuilder {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Default)]
struct Section {
    count: u32,
    entries: Vec<u8>,
}
impl Section {
    fn entry(&mut self) -> &mut Vec<u8> {
        self.count += 1;
        &mut self.entries
    }
}

/// Encodes MVP sections in standard order. Add all function imports first,
/// since the Wasm function index space places imports before definitions.
#[derive(Default)]
pub struct WasmBuilder {
    sections: [Section; 12],
    start: Option<u32>,
}
impl WasmBuilder {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add_type(
        &mut self,
        params: impl AsRef<[ValType]>,
        results: impl AsRef<[ValType]>,
    ) -> u32 {
        let idx = self.sections[1].count;
        let out = self.sections[1].entry();
        out.push(0x60);
        for types in [params.as_ref(), results.as_ref()] {
            unsigned(out, types.len() as u32);
            out.extend(types.iter().map(|&ty| ty as u8));
        }
        idx
    }
    pub fn add_import_func(&mut self, module: &str, name: &str, ty: u32) -> u32 {
        let idx = self.sections[2].count;
        let out = self.sections[2].entry();
        bytes(out, module.as_bytes());
        bytes(out, name.as_bytes());
        out.push(0);
        unsigned(out, ty);
        idx
    }
    pub fn add_memory(&mut self, min: u32, max: Option<u32>) -> u32 {
        let out = self.sections[5].entry();
        out.push(u8::from(max.is_some()));
        unsigned(out, min);
        if let Some(n) = max {
            unsigned(out, n);
        }
        self.export("memory", 2, 0);
        0
    }
    pub fn add_global(&mut self, initial: Val, mutable: bool) -> u32 {
        let idx = self.sections[6].count;
        let out = self.sections[6].entry();
        out.extend([initial.ty() as u8, u8::from(mutable)]);
        emit_const(out, initial);
        out.push(11);
        idx
    }
    fn export(&mut self, name: &str, kind: u8, idx: u32) {
        let out = self.sections[7].entry();
        bytes(out, name.as_bytes());
        out.push(kind);
        unsigned(out, idx);
    }
    pub fn set_start(&mut self, idx: u32) {
        self.start = Some(idx);
    }
    /// Locals exclude parameters. A name exports the function, None keeps it private.
    pub fn add_func<'a>(
        &mut self,
        ty: u32,
        locals: impl AsRef<[ValType]>,
        body: impl AsRef<[u8]>,
        export: impl Into<Option<&'a str>>,
    ) -> u32 {
        let idx = self.sections[2].count + self.sections[3].count;
        unsigned(self.sections[3].entry(), ty);
        if let Some(name) = export.into() {
            self.export(name, 0, idx);
        }
        let mut data = Vec::new();
        let locals = locals.as_ref();
        unsigned(&mut data, locals.len() as u32);
        for &ty in locals {
            data.extend([1, ty as u8]);
        }
        data.extend(terminated(body.as_ref()));
        bytes(self.sections[10].entry(), &data);
        idx
    }
    pub fn add_data_segment(&mut self, offset: u32, data: impl AsRef<[u8]>) {
        let out = self.sections[11].entry();
        out.push(0);
        emit_const(out, Val::I32(offset as i32));
        out.push(11);
        bytes(out, data.as_ref());
    }
    pub fn finish(&self) -> Vec<u8> {
        let mut result = HEADER.to_vec();
        for (id, section) in self.sections.iter().enumerate() {
            let mut payload = Vec::new();
            if let (8, Some(index)) = (id, self.start) {
                unsigned(&mut payload, index);
            } else if section.count != 0 {
                unsigned(&mut payload, section.count);
                payload.extend_from_slice(&section.entries);
            } else {
                continue;
            }
            result.push(id as u8);
            bytes(&mut result, &payload);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ValType::{F32, F64, I32, I64};

    struct NoHost;
    impl HostResolver for NoHost {
        fn call(
            &mut self,
            module: &str,
            name: &str,
            _args: &[Val],
            _memory: &mut [u8],
        ) -> Result<Vec<Val>, WasmError> {
            Err(WasmError::UnknownImport(module.into(), name.into()))
        }
    }
    fn instance(b: &WasmBuilder) -> Instance {
        Instance::instantiate(Module::decode(&b.finish()).unwrap(), &mut NoHost).unwrap()
    }
    fn build(params: &[ValType], results: &[ValType], body: impl AsRef<[u8]>) -> WasmBuilder {
        let mut b = WasmBuilder::new();
        let ty = b.add_type(params, results);
        b.add_func(ty, [], body, "run");
        b
    }
    fn run(vm: &mut Instance, args: &[Val]) -> Result<Vec<Val>, WasmError> {
        vm.call("run", args, &mut NoHost)
    }

    #[test]
    fn invalid_headers_sections_and_truncated_expressions() {
        assert_eq!(
            Module::decode(b"oops").unwrap_err(),
            WasmError::InvalidMagic
        );
        assert_eq!(
            Module::decode(b"\0asm\x02\0\0\0").unwrap_err(),
            WasmError::UnsupportedVersion
        );
        for tail in [
            &[1, 1, 0, 1, 1, 0][..],
            &[2, 1, 0, 1, 1, 0],
            &[12, 0],
            &[1, 10, 0],
            &[3, 2, 1, 0],
        ] {
            assert!(Module::decode(&[HEADER, tail].concat()).is_err());
        }
        let bytes = build(&[], &[I32], CodeBuilder::new().i32_const(11)).finish();
        for end in 9..bytes.len() {
            if let Ok(module) = Module::decode(&bytes[..end]) {
                assert!(module.functions.is_empty());
            }
        }
        assert_eq!(
            run(
                &mut instance(&build(&[], &[I32], CodeBuilder::new().i32_const(11))),
                &[]
            ),
            Ok(vec![Val::I32(11)])
        );
    }

    #[test]
    fn leb128_extremes_and_overflow() {
        for n in [i64::MIN, i64::MAX, -65, -64, -1, 0, 63, 64, i32::MIN as i64] {
            let mut out = Vec::new();
            signed(&mut out, n);
            assert_eq!(Reader(&out).leb(64, true), Ok(n as i128));
        }
        assert_eq!(Reader(&[255, 255, 255, 255, 15]).u32(), Ok(u32::MAX));
        assert_eq!(
            Reader(&[255, 255, 255, 255, 255, 255, 255, 255, 255, 1]).unsigned(64),
            Ok(u64::MAX)
        );
        assert!(Reader(&[128; 5]).u32().is_err());
        assert!(Reader(&[255, 255, 255, 255, 16]).u32().is_err());
        assert!(Reader(&[255, 255, 255, 255, 8]).leb(32, true).is_err());
        assert!(
            Reader(&[255, 255, 255, 255, 255, 255, 255, 255, 255, 1])
                .leb(64, true)
                .is_err()
        );
        assert_eq!(Reader(&[128]).u32(), Err(UnexpectedEof));
    }

    #[test]
    fn validation_rejects_bad_stack_labels_locals_and_immutable_globals() {
        for body in [
            &[0x6a][..],
            &[12, 1],
            &[0x20, 0],
            &[0x41, 1],
            &[5],
            &[0xff],
            &[0x41, 1, 4, 0x7f, 0x41, 2, 11, 26],
        ] {
            assert!(
                Module::decode(&build(&[], &[], body).finish()).is_err(),
                "{body:?}"
            );
        }
        let mut b = build(&[], &[], CodeBuilder::new().i32_const(4).global_set(0));
        b.add_global(Val::I32(0), false);
        assert_eq!(Module::decode(&b.finish()).unwrap_err(), TypeMismatch);
    }

    #[test]
    fn factorial_loop_branches_and_call() {
        let mut b = WasmBuilder::new();
        let ty = b.add_type([I32], [I32]);
        let f = b.add_func(
            ty,
            [I32],
            CodeBuilder::new()
                .i32_const(1)
                .local_set(1)
                .block()
                .loop_()
                .local_get(0)
                .i32_eqz()
                .br_if(1)
                .local_get(1)
                .local_get(0)
                .i32_mul()
                .local_set(1)
                .local_get(0)
                .i32_const(1)
                .i32_sub()
                .local_set(0)
                .br(0)
                .end()
                .end()
                .local_get(1),
            None,
        );
        b.add_func(ty, [], CodeBuilder::new().local_get(0).call(f), "run");
        let mut vm = instance(&b);
        assert_eq!(run(&mut vm, &[Val::I32(6)]), Ok(vec![Val::I32(720)]));
        assert_eq!(run(&mut vm, &[Val::I32(0)]), Ok(vec![Val::I32(1)]));
        assert_eq!(run(&mut vm, &[Val::F32(1.)]), Err(TypeMismatch));
    }

    #[test]
    fn typed_if_else_and_branch_table_unwind() {
        let mut b = build(
            &[I32],
            &[I32],
            CodeBuilder::new()
                .local_get(0)
                .raw(&[4, 0x7f])
                .i32_const(7)
                .else_()
                .i32_const(-3)
                .end(),
        );
        b.add_func(
            0,
            [],
            CodeBuilder::new()
                .block()
                .block()
                .local_get(0)
                .raw(&[14, 1, 0, 1])
                .end()
                .i32_const(5)
                .return_()
                .end()
                .i32_const(9),
            "table",
        );
        let mut vm = instance(&b);
        for (n, v, t) in [(0, -3, 5), (1, 7, 9), (-1, 7, 9)] {
            assert_eq!(run(&mut vm, &[Val::I32(n)]), Ok(vec![Val::I32(v)]));
            assert_eq!(
                vm.call("table", &[Val::I32(n)], &mut NoHost),
                Ok(vec![Val::I32(t)])
            );
        }
    }

    #[test]
    fn function_table_and_indirect_call() {
        let mut b = WasmBuilder::new();
        let ty = b.add_type([], [I32]);
        b.add_func(ty, [], CodeBuilder::new().i32_const(123), None);
        let entry = b.add_type([I32], [I32]);
        b.add_func(
            entry,
            [],
            CodeBuilder::new().local_get(0).raw(&[17, 0, 0]),
            "run",
        );
        b.sections[4].entry().extend([0x70, 0, 2]);
        b.sections[9].entry().extend([0, 0x41, 0, 11, 1, 0]);
        let mut vm = instance(&b);
        assert_eq!(run(&mut vm, &[Val::I32(0)]), Ok(vec![Val::I32(123)]));
        assert!(matches!(
            run(&mut vm, &[Val::I32(1)]),
            Err(WasmError::Trap(_))
        ));
    }

    #[test]
    fn start_and_mutable_global_persist() {
        let mut b = build(
            &[],
            &[I64],
            CodeBuilder::new()
                .global_get(0)
                .i64_const(1)
                .op(0x7c)
                .global_set(0)
                .global_get(0),
        );
        b.add_global(Val::I64(0), true);
        let ty = b.add_type([], []);
        let idx = b.add_func(ty, [], CodeBuilder::new().i64_const(99).global_set(0), None);
        b.set_start(idx);
        let mut vm = instance(&b);
        assert_eq!(run(&mut vm, &[]), Ok(vec![Val::I64(100)]));
        assert_eq!(run(&mut vm, &[]), Ok(vec![Val::I64(101)]));
    }

    #[test]
    fn data_unaligned_memory_sign_extension_and_bounds() {
        let mut b = build(
            &[I32],
            &[I32],
            CodeBuilder::new()
                .local_get(0)
                .i32_const(0)
                .raw(&[0x28, 2, 5, 0x36, 2, 0])
                .local_get(0)
                .raw(&[0x2e, 1, 1]),
        );
        b.add_memory(1, None);
        b.add_data_segment(5, [1, 2, 255, 4]);
        let mut vm = instance(&b);
        assert_eq!(run(&mut vm, &[Val::I32(13)]), Ok(vec![Val::I32(-254)]));
        assert_eq!(&vm.memory()[13..17], &[1, 2, 255, 4]);
        assert_eq!(run(&mut vm, &[Val::I32(65533)]), Err(OutOfBoundsMemory));
        assert_eq!(run(&mut vm, &[Val::I32(-1)]), Err(OutOfBoundsMemory));
        assert_eq!(vm.write_bytes(usize::MAX, &[0]), Err(OutOfBoundsMemory));
        b.add_data_segment(65535, b"ab");
        assert_eq!(
            Instance::instantiate(Module::decode(&b.finish()).unwrap(), &mut NoHost).unwrap_err(),
            OutOfBoundsMemory
        );
    }

    #[test]
    fn private_imported_memory_and_growth_limits() {
        let mut b = build(&[I32], &[I32], [0x20, 0, 0x40, 0]);
        b.sections[2]
            .entry()
            .extend(b"\x03env\x06memory\x02\x01\x01\x02");
        let mut vm = instance(&b);
        for (delta, expected) in [(1, 1), (1, -1), (-1, -1), (0, 2)] {
            assert_eq!(
                run(&mut vm, &[Val::I32(delta)]),
                Ok(vec![Val::I32(expected)])
            );
        }
        assert_eq!(vm.memory().len(), 2 * PAGE);
        assert!(vm.memory().iter().all(|&b| b == 0));
        let mut b = WasmBuilder::new();
        b.add_memory(257, None);
        assert_eq!(
            Instance::instantiate(Module::decode(&b.finish()).unwrap(), &mut NoHost).unwrap_err(),
            OutOfBoundsMemory
        );
    }

    #[test]
    fn division_traps_wrapping_and_unsigned_ops() {
        for (op, a, b, expected) in [
            (0x6a, i32::MAX, 1, i32::MIN),
            (0x6f, i32::MIN, -1, 0),
            (0x6e, -1, 2, i32::MAX),
            (0x49, -1, 5, 0),
            (0x4e, 1, -1, 1),
            (0x77, 1, 33, 2),
        ] {
            let mut vm = instance(&build(
                &[],
                &[I32],
                CodeBuilder::new().i32_const(a).i32_const(b).op(op),
            ));
            assert_eq!(run(&mut vm, &[]), Ok(vec![Val::I32(expected)]));
        }
        let mut vm = instance(&build(
            &[I32],
            &[I32],
            CodeBuilder::new()
                .i32_const(i32::MIN)
                .local_get(0)
                .i32_div_s(),
        ));
        assert_eq!(run(&mut vm, &[Val::I32(0)]), Err(WasmError::DivisionByZero));
        assert!(matches!(
            run(&mut vm, &[Val::I32(-1)]),
            Err(WasmError::Trap(_))
        ));
        assert_eq!(
            run(&mut vm, &[Val::I32(2)]),
            Ok(vec![Val::I32(i32::MIN / 2)])
        );
    }

    #[test]
    fn float_min_nan_signed_zero_and_truncation() {
        let mut vm = instance(&build(
            &[F32],
            &[F32],
            CodeBuilder::new().local_get(0).f32_const(0.).op(0x96),
        ));
        assert!(
            matches!(run(&mut vm,&[Val::F32(-0.)]).unwrap()[0],Val::F32(f) if f.is_sign_negative())
        );
        assert!(matches!(run(&mut vm,&[Val::F32(f32::NAN)]).unwrap()[0],Val::F32(f) if f.is_nan()));
        let mut vm = instance(&build(&[F64], &[I32], [0x20, 0, 0xaa]));
        assert_eq!(
            run(&mut vm, &[Val::F64(-2147483648.75)]),
            Ok(vec![Val::I32(i32::MIN)])
        );
        for n in [f64::NAN, f64::INFINITY, 2147483648.] {
            assert!(matches!(
                run(&mut vm, &[Val::F64(n)]),
                Err(WasmError::Trap(_))
            ));
        }
    }

    #[test]
    fn fuel_exhaustion_and_call_depth_are_recoverable() {
        let mut b = build(&[], &[], CodeBuilder::new().loop_().br(0).end());
        b.add_func(0, [], CodeBuilder::new().call(1), "recursive");
        b.add_func(0, [], [], "empty");
        let mut vm = instance(&b);
        vm.set_fuel(53);
        assert_eq!(run(&mut vm, &[]), Err(WasmError::FuelExhausted));
        assert_eq!(vm.remaining_fuel(), 0);
        vm.set_fuel(200);
        assert_eq!(
            vm.call("recursive", &[], &mut NoHost),
            Err(WasmError::CallDepthExceeded)
        );
        assert_eq!(vm.call("empty", &[], &mut NoHost), Ok(vec![]));
    }
}
