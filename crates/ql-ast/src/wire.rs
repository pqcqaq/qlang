//! QFW: the deterministic binary wire format of the front end.
//!
//! QFW carries one stage of front-end state between the `ql` driver and an
//! out-of-process front end (the self-hosted `qlf`). It is a bootstrap
//! boundary, so the format has to be:
//!
//! - deterministic: the same in-memory tree always produces the same bytes,
//!   which the driver re-checks by decoding and re-encoding every payload;
//! - self-describing enough to reject foreign input: magic, stage, format
//!   version, stage version and the source SHA-256 all live in the header;
//! - total on bad input: a decoder returns [`WireError`] and never panics, and
//!   every length is bounded by the bytes that are actually left.
//!
//! # Framing
//!
//! ```text
//! offset size field
//! 0      4    magic "QFW1"
//! 4      1    stage (1 = AST, 2 = HIR)
//! 5      2    QFW format version, little endian
//! 7      32   SHA-256 of the source bytes the payload was produced from
//! 39     4    payload length in bytes, little endian
//! 43     ..   payload
//! ```
//!
//! The payload starts with a per-stage wire version (`u16`, little endian).
//!
//! # Version policy
//!
//! [`QFW_FORMAT_VERSION`] changes only when the framing above changes.
//! [`AST_WIRE_VERSION`] must be bumped whenever the set, order or meaning of
//! the encoded AST fields changes; a decoder rejects any payload whose stage
//! version it does not know, so old readers never mis-parse new payloads.
//! The HIR stage keeps its own version in `ql-hir`'s wire module and follows
//! the same rule.

use std::fmt;

use ql_span::Span;

use crate::expr::{
    BinaryOp, CallArg, Expr, ExprKind, MatchArm, StructLiteralField, UnaryOp,
};
use crate::items::{
    EnumDecl, EnumVariant, ExtendBlock, ExternBlock, FieldDecl, FunctionDecl, GenericParam,
    GlobalDecl, ImplBlock, Item, ItemKind, Module, PackageDecl, Param, ReceiverKind, StructDecl,
    TraitDecl, TypeAliasDecl, UseDecl, UseItem, VariantFields, Visibility, WherePredicate,
};
use crate::path::Path;
use crate::pattern::{ClosureParam, Pattern, PatternField, PatternKind};
use crate::stmt::{Block, Stmt, StmtKind};
use crate::types::{TypeExpr, TypeExprKind};

/// Magic bytes at the start of every QFW file.
pub const QFW_MAGIC: [u8; 4] = *b"QFW1";
/// Version of the framing (magic, stage byte, header fields, payload prefix).
pub const QFW_FORMAT_VERSION: u16 = 1;
/// Stage byte for an AST payload produced by `ql-parser`.
pub const STAGE_AST: u8 = 1;
/// Stage byte for a HIR payload produced by `ql-hir`'s lowering pass.
pub const STAGE_HIR: u8 = 2;
/// Version of the AST payload layout. Bump on any encoded field change.
pub const AST_WIRE_VERSION: u16 = 1;
/// Total size of the fixed QFW header in bytes.
pub const QFW_HEADER_LEN: usize = 43;
/// Maximum nesting depth accepted while decoding, so hostile input cannot
/// overflow the stack through recursion.
pub const MAX_WIRE_DEPTH: u32 = 256;
/// Maximum number of elements in any encoded sequence. Every element occupies
/// at least one byte, so a real payload is already bounded by its own length;
/// this cap only keeps a forged count from reserving a huge `Vec` up front.
pub const MAX_WIRE_ITEMS: u32 = 8_000_000;

/// A rejected QFW payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireError {
    message: String,
}

impl WireError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for WireError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for WireError {}

/// Message digest used in the QFW header.
///
/// A small in-tree SHA-256 keeps the wire boundary dependency-free: the
/// workspace does not otherwise depend on a hashing crate, and adding one just
/// for a header check would also churn `Cargo.lock`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_length = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut schedule = [0u32; 64];
        for index in 0..16 {
            let base = index * 4;
            schedule[index] = u32::from_be_bytes([
                chunk[base],
                chunk[base + 1],
                chunk[base + 2],
                chunk[base + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(majority);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

/// Parsed QFW header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QfwHeader {
    pub stage: u8,
    pub format_version: u16,
    pub source_sha256: [u8; 32],
    pub payload_len: u32,
}

/// Wrap `payload` in a QFW header for `stage`.
pub fn encode_qfw(stage: u8, source_sha256: [u8; 32], payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(QFW_HEADER_LEN + payload.len());
    bytes.extend_from_slice(&QFW_MAGIC);
    bytes.push(stage);
    bytes.extend_from_slice(&QFW_FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&source_sha256);
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// Validate the header of `bytes` and return it together with the payload.
///
/// Rejects a wrong magic, a different stage, an unknown format version, a
/// payload length that does not match the remaining bytes and trailing bytes
/// after the payload.
pub fn decode_qfw(bytes: &[u8], expected_stage: u8) -> Result<(QfwHeader, &[u8]), WireError> {
    if bytes.len() < QFW_HEADER_LEN {
        return Err(WireError::new(format!(
            "QFW payload is too short for a header: {} bytes",
            bytes.len()
        )));
    }
    if bytes[0..4] != QFW_MAGIC {
        return Err(WireError::new("QFW payload does not start with the QFW1 magic"));
    }
    let stage = bytes[4];
    let format_version = u16::from_le_bytes([bytes[5], bytes[6]]);
    if format_version != QFW_FORMAT_VERSION {
        return Err(WireError::new(format!(
            "QFW format version {format_version} is not supported (expected {QFW_FORMAT_VERSION})"
        )));
    }
    if stage != expected_stage {
        return Err(WireError::new(format!(
            "QFW stage {stage} is not the expected stage {expected_stage}"
        )));
    }
    let mut source_sha256 = [0u8; 32];
    source_sha256.copy_from_slice(&bytes[7..39]);
    let payload_len = u32::from_le_bytes([bytes[39], bytes[40], bytes[41], bytes[42]]) as usize;
    let expected_len = QFW_HEADER_LEN
        .checked_add(payload_len)
        .ok_or_else(|| WireError::new("QFW payload length overflows"))?;
    if bytes.len() != expected_len {
        return Err(WireError::new(format!(
            "QFW payload length {} does not match the {} bytes present",
            payload_len,
            bytes.len().saturating_sub(QFW_HEADER_LEN)
        )));
    }
    Ok((
        QfwHeader {
            stage,
            format_version,
            source_sha256,
            payload_len: payload_len as u32,
        },
        &bytes[QFW_HEADER_LEN..],
    ))
}

/// Append-only little-endian writer for QFW payloads.
#[derive(Debug, Default)]
pub struct WireWriter {
    bytes: Vec<u8>,
}

impl WireWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    pub fn str(&mut self, value: &str) {
        self.u32(value.len() as u32);
        self.bytes.extend_from_slice(value.as_bytes());
    }

    pub fn opt_str(&mut self, value: Option<&str>) {
        match value {
            Some(text) => {
                self.u8(1);
                self.str(text);
            }
            None => self.u8(0),
        }
    }

    pub fn span(&mut self, span: Span) {
        self.u64(span.start as u64);
        self.u64(span.end as u64);
    }
}

/// Bounds-checked little-endian reader for QFW payloads.
#[derive(Debug)]
pub struct WireReader<'a> {
    bytes: &'a [u8],
    offset: usize,
    depth: u32,
}

impl<'a> WireReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            offset: 0,
            depth: 0,
        }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn error(&self, message: impl AsRef<str>) -> WireError {
        WireError::new(format!(
            "QFW decode error at payload byte {}: {}",
            self.offset,
            message.as_ref()
        ))
    }

    /// Fail unless every byte of the payload has been consumed.
    pub fn finish(self) -> Result<(), WireError> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(self.error(format!("{} trailing payload bytes", self.remaining())))
        }
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], WireError> {
        if length > self.remaining() {
            return Err(self.error(format!(
                "need {length} bytes but only {} are left",
                self.remaining()
            )));
        }
        let slice = &self.bytes[self.offset..self.offset + length];
        self.offset += length;
        Ok(slice)
    }

    pub fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, WireError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub fn u32(&mut self) -> Result<u32, WireError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub fn u64(&mut self) -> Result<u64, WireError> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    pub fn bool(&mut self) -> Result<bool, WireError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(self.error(format!("invalid bool byte {other}"))),
        }
    }

    pub fn str(&mut self) -> Result<String, WireError> {
        let length = self.count()?;
        let bytes = self.take(length)?;
        match std::str::from_utf8(bytes) {
            Ok(text) => Ok(text.to_owned()),
            Err(_) => Err(self.error("string is not valid UTF-8")),
        }
    }

    pub fn opt_str(&mut self) -> Result<Option<String>, WireError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.str()?)),
            other => Err(self.error(format!("invalid option tag {other}"))),
        }
    }

    pub fn span(&mut self) -> Result<Span, WireError> {
        let start = self.usize()?;
        let end = self.usize()?;
        Ok(Span::new(start, end))
    }

    /// Read a `u64` that must fit in `usize` on this platform.
    pub fn usize(&mut self) -> Result<usize, WireError> {
        let value = self.u64()?;
        usize::try_from(value).map_err(|_| self.error(format!("value {value} does not fit in usize")))
    }

    /// Read a sequence length after checking it against the payload left.
    pub fn count(&mut self) -> Result<usize, WireError> {
        let raw = self.u32()?;
        if raw > MAX_WIRE_ITEMS {
            return Err(self.error(format!(
                "sequence length {raw} exceeds the limit {MAX_WIRE_ITEMS}"
            )));
        }
        let count = raw as usize;
        if count > self.remaining() {
            return Err(self.error(format!(
                "sequence length {count} exceeds the {} bytes left",
                self.remaining()
            )));
        }
        Ok(count)
    }

    /// Account for one level of recursive decoding.
    pub fn enter(&mut self) -> Result<(), WireError> {
        self.depth += 1;
        if self.depth > MAX_WIRE_DEPTH {
            return Err(self.error(format!(
                "nesting depth exceeds the limit {MAX_WIRE_DEPTH}"
            )));
        }
        Ok(())
    }

    pub fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
}

fn write_vec<T>(
    writer: &mut WireWriter,
    items: &[T],
    mut write: impl FnMut(&mut WireWriter, &T),
) {
    writer.u32(items.len() as u32);
    for item in items {
        write(writer, item);
    }
}

fn write_opt<T>(
    writer: &mut WireWriter,
    value: Option<&T>,
    mut write: impl FnMut(&mut WireWriter, &T),
) {
    match value {
        Some(item) => {
            writer.u8(1);
            write(writer, item);
        }
        None => writer.u8(0),
    }
}

fn read_vec<T>(
    reader: &mut WireReader<'_>,
    mut read: impl FnMut(&mut WireReader<'_>) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    let count = reader.count()?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(read(reader)?);
    }
    Ok(items)
}

fn read_opt<T>(
    reader: &mut WireReader<'_>,
    mut read: impl FnMut(&mut WireReader<'_>) -> Result<T, WireError>,
) -> Result<Option<T>, WireError> {
    match reader.u8()? {
        0 => Ok(None),
        1 => Ok(Some(read(reader)?)),
        other => Err(reader.error(format!("invalid option tag {other}"))),
    }
}

fn read_tag(reader: &mut WireReader<'_>, limit: u8, what: &str) -> Result<u8, WireError> {
    let tag = reader.u8()?;
    if tag >= limit {
        return Err(reader.error(format!("unknown {what} tag {tag}")));
    }
    Ok(tag)
}

// Stage tags. These numbers are part of the wire format: append new variants at
// the end and bump `AST_WIRE_VERSION`; never renumber an existing tag.
const VISIBILITY_PRIVATE: u8 = 0;
const VISIBILITY_PUBLIC: u8 = 1;

const PARAM_REGULAR: u8 = 0;
const PARAM_RECEIVER: u8 = 1;

const VARIANT_UNIT: u8 = 0;
const VARIANT_TUPLE: u8 = 1;
const VARIANT_STRUCT: u8 = 2;

const ITEM_FUNCTION: u8 = 0;
const ITEM_CONST: u8 = 1;
const ITEM_STATIC: u8 = 2;
const ITEM_STRUCT: u8 = 3;
const ITEM_ENUM: u8 = 4;
const ITEM_TRAIT: u8 = 5;
const ITEM_IMPL: u8 = 6;
const ITEM_EXTEND: u8 = 7;
const ITEM_TYPE_ALIAS: u8 = 8;
const ITEM_EXTERN_BLOCK: u8 = 9;

const TYPE_POINTER: u8 = 0;
const TYPE_ARRAY: u8 = 1;
const TYPE_NAMED: u8 = 2;
const TYPE_TUPLE: u8 = 3;
const TYPE_CALLABLE: u8 = 4;

const STMT_LET: u8 = 0;
const STMT_RETURN: u8 = 1;
const STMT_DEFER: u8 = 2;
const STMT_BREAK: u8 = 3;
const STMT_CONTINUE: u8 = 4;
const STMT_WHILE: u8 = 5;
const STMT_LOOP: u8 = 6;
const STMT_FOR: u8 = 7;
const STMT_EXPR: u8 = 8;

const PATTERN_NAME: u8 = 0;
const PATTERN_OR: u8 = 1;
const PATTERN_TUPLE: u8 = 2;
const PATTERN_ARRAY: u8 = 3;
const PATTERN_PATH: u8 = 4;
const PATTERN_TUPLE_STRUCT: u8 = 5;
const PATTERN_STRUCT: u8 = 6;
const PATTERN_INTEGER: u8 = 7;
const PATTERN_RANGE: u8 = 8;
const PATTERN_STRING: u8 = 9;
const PATTERN_BOOL: u8 = 10;
const PATTERN_NONE: u8 = 11;
const PATTERN_WILDCARD: u8 = 12;

const EXPR_NAME: u8 = 0;
const EXPR_INTEGER: u8 = 1;
const EXPR_STRING: u8 = 2;
const EXPR_BOOL: u8 = 3;
const EXPR_NONE: u8 = 4;
const EXPR_TUPLE: u8 = 5;
const EXPR_ARRAY: u8 = 6;
const EXPR_REPEAT_ARRAY: u8 = 7;
const EXPR_BLOCK: u8 = 8;
const EXPR_UNSAFE: u8 = 9;
const EXPR_GO: u8 = 10;
const EXPR_SCOPE: u8 = 11;
const EXPR_IF: u8 = 12;
const EXPR_MATCH: u8 = 13;
const EXPR_CLOSURE: u8 = 14;
const EXPR_CALL: u8 = 15;
const EXPR_MEMBER: u8 = 16;
const EXPR_BRACKET: u8 = 17;
const EXPR_STRUCT_LITERAL: u8 = 18;
const EXPR_BINARY: u8 = 19;
const EXPR_UNARY: u8 = 20;
const EXPR_QUESTION: u8 = 21;
const EXPR_CAST: u8 = 22;
const EXPR_SIZEOF: u8 = 23;

const CALL_ARG_POSITIONAL: u8 = 0;
const CALL_ARG_NAMED: u8 = 1;

fn visibility_tag(visibility: &Visibility) -> u8 {
    match visibility {
        Visibility::Private => VISIBILITY_PRIVATE,
        Visibility::Public => VISIBILITY_PUBLIC,
    }
}

/// Write a [`Visibility`] (shared with the HIR stage).
pub fn write_visibility(writer: &mut WireWriter, visibility: &Visibility) {
    writer.u8(visibility_tag(visibility));
}

/// Read a [`Visibility`] (shared with the HIR stage).
pub fn read_visibility(reader: &mut WireReader<'_>) -> Result<Visibility, WireError> {
    match read_tag(reader, 2, "visibility")? {
        VISIBILITY_PRIVATE => Ok(Visibility::Private),
        _ => Ok(Visibility::Public),
    }
}

fn receiver_code(kind: ReceiverKind) -> u8 {
    match kind {
        ReceiverKind::ReadOnly => 0,
        ReceiverKind::Mutable => 1,
        ReceiverKind::Move => 2,
        ReceiverKind::Exclusive => 3,
        ReceiverKind::Shared => 4,
    }
}

fn receiver_from_code(reader: &mut WireReader<'_>) -> Result<ReceiverKind, WireError> {
    match read_tag(reader, 5, "receiver")? {
        0 => Ok(ReceiverKind::ReadOnly),
        1 => Ok(ReceiverKind::Mutable),
        2 => Ok(ReceiverKind::Move),
        3 => Ok(ReceiverKind::Exclusive),
        _ => Ok(ReceiverKind::Shared),
    }
}

/// Write a [`ReceiverKind`] (shared with the HIR stage).
pub fn write_receiver_kind(writer: &mut WireWriter, kind: &ReceiverKind) {
    writer.u8(receiver_code(*kind));
}

/// Read a [`ReceiverKind`] (shared with the HIR stage).
pub fn read_receiver_kind(reader: &mut WireReader<'_>) -> Result<ReceiverKind, WireError> {
    receiver_from_code(reader)
}

/// Write a [`BinaryOp`] (shared with the HIR stage).
pub fn write_binary_op(writer: &mut WireWriter, op: &BinaryOp) {
    writer.u8(binary_op_code(*op));
}

/// Read a [`BinaryOp`] (shared with the HIR stage).
pub fn read_binary_op(reader: &mut WireReader<'_>) -> Result<BinaryOp, WireError> {
    binary_op_from_code(reader)
}

/// Write a [`UnaryOp`] (shared with the HIR stage).
pub fn write_unary_op(writer: &mut WireWriter, op: &UnaryOp) {
    writer.u8(unary_op_code(*op));
}

/// Read a [`UnaryOp`] (shared with the HIR stage).
pub fn read_unary_op(reader: &mut WireReader<'_>) -> Result<UnaryOp, WireError> {
    unary_op_from_code(reader)
}

fn binary_op_code(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Assign => 0,
        BinaryOp::OrOr => 1,
        BinaryOp::AndAnd => 2,
        BinaryOp::BitOr => 3,
        BinaryOp::BitXor => 4,
        BinaryOp::BitAnd => 5,
        BinaryOp::Shl => 6,
        BinaryOp::Shr => 7,
        BinaryOp::Add => 8,
        BinaryOp::Sub => 9,
        BinaryOp::Mul => 10,
        BinaryOp::Div => 11,
        BinaryOp::Rem => 12,
        BinaryOp::EqEq => 13,
        BinaryOp::BangEq => 14,
        BinaryOp::Gt => 15,
        BinaryOp::GtEq => 16,
        BinaryOp::Lt => 17,
        BinaryOp::LtEq => 18,
    }
}

fn binary_op_from_code(reader: &mut WireReader<'_>) -> Result<BinaryOp, WireError> {
    Ok(match read_tag(reader, 19, "binary operator")? {
        0 => BinaryOp::Assign,
        1 => BinaryOp::OrOr,
        2 => BinaryOp::AndAnd,
        3 => BinaryOp::BitOr,
        4 => BinaryOp::BitXor,
        5 => BinaryOp::BitAnd,
        6 => BinaryOp::Shl,
        7 => BinaryOp::Shr,
        8 => BinaryOp::Add,
        9 => BinaryOp::Sub,
        10 => BinaryOp::Mul,
        11 => BinaryOp::Div,
        12 => BinaryOp::Rem,
        13 => BinaryOp::EqEq,
        14 => BinaryOp::BangEq,
        15 => BinaryOp::Gt,
        16 => BinaryOp::GtEq,
        17 => BinaryOp::Lt,
        _ => BinaryOp::LtEq,
    })
}

fn unary_op_code(op: UnaryOp) -> u8 {
    match op {
        UnaryOp::Not => 0,
        UnaryOp::BitNot => 1,
        UnaryOp::Neg => 2,
        UnaryOp::Await => 3,
        UnaryOp::Spawn => 4,
        UnaryOp::Deref => 5,
        UnaryOp::AddressOf => 6,
    }
}

fn unary_op_from_code(reader: &mut WireReader<'_>) -> Result<UnaryOp, WireError> {
    Ok(match read_tag(reader, 7, "unary operator")? {
        0 => UnaryOp::Not,
        1 => UnaryOp::BitNot,
        2 => UnaryOp::Neg,
        3 => UnaryOp::Await,
        4 => UnaryOp::Spawn,
        5 => UnaryOp::Deref,
        _ => UnaryOp::AddressOf,
    })
}

/// Write a [`Path`] (shared with the HIR stage).
pub fn write_path(writer: &mut WireWriter, path: &Path) {
    write_vec(writer, &path.segments, |writer, segment| {
        writer.str(segment);
    });
    write_vec(writer, &path.segment_spans, |writer, span| {
        writer.span(*span);
    });
}

/// Read a [`Path`] (shared with the HIR stage).
pub fn read_path(reader: &mut WireReader<'_>) -> Result<Path, WireError> {
    let segments = read_vec(reader, |reader| reader.str())?;
    let segment_spans = read_vec(reader, |reader| reader.span())?;
    if segments.len() != segment_spans.len() {
        return Err(reader.error(format!(
            "path has {} segments but {} segment spans",
            segments.len(),
            segment_spans.len()
        )));
    }
    Ok(Path::with_spans(segments, segment_spans))
}

/// Write a [`PackageDecl`] (shared with the HIR stage).
pub fn write_package_decl(writer: &mut WireWriter, package: &PackageDecl) {
    write_path(writer, &package.path);
}

/// Read a [`PackageDecl`] (shared with the HIR stage).
pub fn read_package_decl(reader: &mut WireReader<'_>) -> Result<PackageDecl, WireError> {
    Ok(PackageDecl {
        path: read_path(reader)?,
    })
}

/// Write a [`UseDecl`] (shared with the HIR stage).
pub fn write_use_decl(writer: &mut WireWriter, use_decl: &UseDecl) {
    write_path(writer, &use_decl.prefix);
    write_opt(writer, use_decl.group.as_ref(), |writer, group| {
        write_vec(writer, group, |writer, item| {
            writer.str(&item.name);
            writer.span(item.name_span);
            writer.opt_str(item.alias.as_deref());
            write_opt(writer, item.alias_span.as_ref(), |writer, span| {
                writer.span(*span);
            });
        });
    });
    writer.opt_str(use_decl.alias.as_deref());
    write_opt(writer, use_decl.alias_span.as_ref(), |writer, span| {
        writer.span(*span);
    });
}

/// Read a [`UseDecl`] (shared with the HIR stage).
pub fn read_use_decl(reader: &mut WireReader<'_>) -> Result<UseDecl, WireError> {
    let prefix = read_path(reader)?;
    let group = read_opt(reader, |reader| {
        read_vec(reader, |reader| {
            Ok(UseItem {
                name: reader.str()?,
                name_span: reader.span()?,
                alias: reader.opt_str()?,
                alias_span: read_opt(reader, |reader| reader.span())?,
            })
        })
    })?;
    let alias = reader.opt_str()?;
    let alias_span = read_opt(reader, |reader| reader.span())?;
    Ok(UseDecl {
        prefix,
        group,
        alias,
        alias_span,
    })
}

fn write_generic_param(writer: &mut WireWriter, param: &GenericParam) {
    writer.str(&param.name);
    writer.span(param.name_span);
    write_vec(writer, &param.bounds, write_path);
}

fn read_generic_param(reader: &mut WireReader<'_>) -> Result<GenericParam, WireError> {
    Ok(GenericParam {
        name: reader.str()?,
        name_span: reader.span()?,
        bounds: read_vec(reader, read_path)?,
    })
}

fn write_where_predicate(writer: &mut WireWriter, predicate: &WherePredicate) {
    write_type_expr(writer, &predicate.target);
    write_vec(writer, &predicate.bounds, write_path);
}

fn read_where_predicate(reader: &mut WireReader<'_>) -> Result<WherePredicate, WireError> {
    Ok(WherePredicate {
        target: read_type_expr(reader)?,
        bounds: read_vec(reader, read_path)?,
    })
}

fn write_type_expr(writer: &mut WireWriter, ty: &TypeExpr) {
    writer.span(ty.span);
    match &ty.kind {
        TypeExprKind::Pointer { is_const, inner } => {
            writer.u8(TYPE_POINTER);
            writer.bool(*is_const);
            write_type_expr(writer, inner);
        }
        TypeExprKind::Array { element, len } => {
            writer.u8(TYPE_ARRAY);
            write_type_expr(writer, element);
            writer.str(len);
        }
        TypeExprKind::Named { path, args } => {
            writer.u8(TYPE_NAMED);
            write_path(writer, path);
            write_vec(writer, args, write_type_expr);
        }
        TypeExprKind::Tuple(items) => {
            writer.u8(TYPE_TUPLE);
            write_vec(writer, items, write_type_expr);
        }
        TypeExprKind::Callable { params, ret } => {
            writer.u8(TYPE_CALLABLE);
            write_vec(writer, params, write_type_expr);
            write_type_expr(writer, ret);
        }
    }
}

fn read_type_expr(reader: &mut WireReader<'_>) -> Result<TypeExpr, WireError> {
    reader.enter()?;
    let result = read_type_expr_inner(reader);
    reader.leave();
    result
}

fn read_type_expr_inner(reader: &mut WireReader<'_>) -> Result<TypeExpr, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 5, "type")? {
        TYPE_POINTER => TypeExprKind::Pointer {
            is_const: reader.bool()?,
            inner: Box::new(read_type_expr(reader)?),
        },
        TYPE_ARRAY => TypeExprKind::Array {
            element: Box::new(read_type_expr(reader)?),
            len: reader.str()?,
        },
        TYPE_NAMED => TypeExprKind::Named {
            path: read_path(reader)?,
            args: read_vec(reader, read_type_expr)?,
        },
        TYPE_TUPLE => TypeExprKind::Tuple(read_vec(reader, read_type_expr)?),
        _ => TypeExprKind::Callable {
            params: read_vec(reader, read_type_expr)?,
            ret: Box::new(read_type_expr(reader)?),
        },
    };
    Ok(TypeExpr { span, kind })
}

/// Write the AST payload body of a [`Module`].
pub fn write_module(writer: &mut WireWriter, module: &Module) {
    write_opt(writer, module.package.as_ref(), write_package_decl);
    write_vec(writer, &module.uses, write_use_decl);
    write_vec(writer, &module.items, write_item);
}

/// Read the AST payload body of a [`Module`].
pub fn read_module(reader: &mut WireReader<'_>) -> Result<Module, WireError> {
    Ok(Module {
        package: read_opt(reader, read_package_decl)?,
        uses: read_vec(reader, read_use_decl)?,
        items: read_vec(reader, read_item)?,
    })
}

fn write_item(writer: &mut WireWriter, item: &Item) {
    writer.span(item.span);
    match &item.kind {
        ItemKind::Function(function) => {
            writer.u8(ITEM_FUNCTION);
            write_function_decl(writer, function);
        }
        ItemKind::Const(global) => {
            writer.u8(ITEM_CONST);
            write_global_decl(writer, global);
        }
        ItemKind::Static(global) => {
            writer.u8(ITEM_STATIC);
            write_global_decl(writer, global);
        }
        ItemKind::Struct(decl) => {
            writer.u8(ITEM_STRUCT);
            write_struct_decl(writer, decl);
        }
        ItemKind::Enum(decl) => {
            writer.u8(ITEM_ENUM);
            write_enum_decl(writer, decl);
        }
        ItemKind::Trait(decl) => {
            writer.u8(ITEM_TRAIT);
            write_trait_decl(writer, decl);
        }
        ItemKind::Impl(block) => {
            writer.u8(ITEM_IMPL);
            write_impl_block(writer, block);
        }
        ItemKind::Extend(block) => {
            writer.u8(ITEM_EXTEND);
            write_extend_block(writer, block);
        }
        ItemKind::TypeAlias(decl) => {
            writer.u8(ITEM_TYPE_ALIAS);
            write_type_alias_decl(writer, decl);
        }
        ItemKind::ExternBlock(block) => {
            writer.u8(ITEM_EXTERN_BLOCK);
            write_extern_block(writer, block);
        }
    }
}

fn read_item(reader: &mut WireReader<'_>) -> Result<Item, WireError> {
    reader.enter()?;
    let result = read_item_inner(reader);
    reader.leave();
    result
}

fn read_item_inner(reader: &mut WireReader<'_>) -> Result<Item, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 10, "item")? {
        ITEM_FUNCTION => ItemKind::Function(read_function_decl(reader)?),
        ITEM_CONST => ItemKind::Const(read_global_decl(reader)?),
        ITEM_STATIC => ItemKind::Static(read_global_decl(reader)?),
        ITEM_STRUCT => ItemKind::Struct(read_struct_decl(reader)?),
        ITEM_ENUM => ItemKind::Enum(read_enum_decl(reader)?),
        ITEM_TRAIT => ItemKind::Trait(read_trait_decl(reader)?),
        ITEM_IMPL => ItemKind::Impl(read_impl_block(reader)?),
        ITEM_EXTEND => ItemKind::Extend(read_extend_block(reader)?),
        ITEM_TYPE_ALIAS => ItemKind::TypeAlias(read_type_alias_decl(reader)?),
        _ => ItemKind::ExternBlock(read_extern_block(reader)?),
    };
    Ok(Item { span, kind })
}

fn write_function_decl(writer: &mut WireWriter, function: &FunctionDecl) {
    writer.span(function.span);
    write_visibility(writer, &function.visibility);
    writer.bool(function.is_async);
    writer.bool(function.is_unsafe);
    writer.opt_str(function.abi.as_deref());
    write_vec(writer, &function.generics, write_generic_param);
    writer.str(&function.name);
    writer.span(function.name_span);
    write_vec(writer, &function.params, write_param);
    write_opt(writer, function.return_type.as_ref(), write_type_expr);
    write_vec(writer, &function.where_clause, write_where_predicate);
    write_opt(writer, function.body.as_ref(), write_block);
}

fn read_function_decl(reader: &mut WireReader<'_>) -> Result<FunctionDecl, WireError> {
    reader.enter()?;
    let result = read_function_decl_inner(reader);
    reader.leave();
    result
}

fn read_function_decl_inner(reader: &mut WireReader<'_>) -> Result<FunctionDecl, WireError> {
    Ok(FunctionDecl {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        is_async: reader.bool()?,
        is_unsafe: reader.bool()?,
        abi: reader.opt_str()?,
        generics: read_vec(reader, read_generic_param)?,
        name: reader.str()?,
        name_span: reader.span()?,
        params: read_vec(reader, read_param)?,
        return_type: read_opt(reader, read_type_expr)?,
        where_clause: read_vec(reader, read_where_predicate)?,
        body: read_opt(reader, read_block)?,
    })
}

fn write_param(writer: &mut WireWriter, param: &Param) {
    match param {
        Param::Regular {
            name,
            name_span,
            ty,
            is_borrow,
            default,
        } => {
            writer.u8(PARAM_REGULAR);
            writer.str(name);
            writer.span(*name_span);
            write_type_expr(writer, ty);
            writer.bool(*is_borrow);
            write_opt(writer, default.as_deref(), write_expr);
        }
        Param::Receiver { kind, span } => {
            writer.u8(PARAM_RECEIVER);
            writer.u8(receiver_code(*kind));
            writer.span(*span);
        }
    }
}

fn read_param(reader: &mut WireReader<'_>) -> Result<Param, WireError> {
    match read_tag(reader, 2, "parameter")? {
        PARAM_REGULAR => Ok(Param::Regular {
            name: reader.str()?,
            name_span: reader.span()?,
            ty: read_type_expr(reader)?,
            is_borrow: reader.bool()?,
            default: read_opt(reader, |reader| read_expr(reader).map(Box::new))?,
        }),
        _ => Ok(Param::Receiver {
            kind: receiver_from_code(reader)?,
            span: reader.span()?,
        }),
    }
}

fn write_global_decl(writer: &mut WireWriter, global: &GlobalDecl) {
    write_visibility(writer, &global.visibility);
    writer.str(&global.name);
    writer.span(global.name_span);
    write_type_expr(writer, &global.ty);
    write_expr(writer, &global.value);
}

fn read_global_decl(reader: &mut WireReader<'_>) -> Result<GlobalDecl, WireError> {
    Ok(GlobalDecl {
        visibility: read_visibility(reader)?,
        name: reader.str()?,
        name_span: reader.span()?,
        ty: read_type_expr(reader)?,
        value: read_expr(reader)?,
    })
}

fn write_struct_decl(writer: &mut WireWriter, decl: &StructDecl) {
    write_visibility(writer, &decl.visibility);
    writer.bool(decl.is_extern);
    writer.bool(decl.is_data);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_vec(writer, &decl.fields, write_field_decl);
}

fn read_struct_decl(reader: &mut WireReader<'_>) -> Result<StructDecl, WireError> {
    Ok(StructDecl {
        visibility: read_visibility(reader)?,
        is_extern: reader.bool()?,
        is_data: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, read_generic_param)?,
        fields: read_vec(reader, read_field_decl)?,
    })
}

fn write_field_decl(writer: &mut WireWriter, field: &FieldDecl) {
    writer.bool(field.is_pub);
    writer.str(&field.name);
    writer.span(field.name_span);
    write_type_expr(writer, &field.ty);
    write_opt(writer, field.default.as_ref(), write_expr);
}

fn read_field_decl(reader: &mut WireReader<'_>) -> Result<FieldDecl, WireError> {
    Ok(FieldDecl {
        is_pub: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        ty: read_type_expr(reader)?,
        default: read_opt(reader, read_expr)?,
    })
}

fn write_enum_decl(writer: &mut WireWriter, decl: &EnumDecl) {
    write_visibility(writer, &decl.visibility);
    writer.bool(decl.is_extern);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_vec(writer, &decl.variants, |writer, variant| {
        writer.str(&variant.name);
        writer.span(variant.name_span);
        match &variant.fields {
            VariantFields::Unit => writer.u8(VARIANT_UNIT),
            VariantFields::Tuple(items) => {
                writer.u8(VARIANT_TUPLE);
                write_vec(writer, items, write_type_expr);
            }
            VariantFields::Struct(fields) => {
                writer.u8(VARIANT_STRUCT);
                write_vec(writer, fields, write_field_decl);
            }
        }
    });
}

fn read_enum_decl(reader: &mut WireReader<'_>) -> Result<EnumDecl, WireError> {
    Ok(EnumDecl {
        visibility: read_visibility(reader)?,
        is_extern: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, read_generic_param)?,
        variants: read_vec(reader, |reader| {
            Ok(EnumVariant {
                name: reader.str()?,
                name_span: reader.span()?,
                fields: match read_tag(reader, 3, "variant fields")? {
                    VARIANT_UNIT => VariantFields::Unit,
                    VARIANT_TUPLE => VariantFields::Tuple(read_vec(reader, read_type_expr)?),
                    _ => VariantFields::Struct(read_vec(reader, read_field_decl)?),
                },
            })
        })?,
    })
}

fn write_trait_decl(writer: &mut WireWriter, decl: &TraitDecl) {
    write_visibility(writer, &decl.visibility);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_vec(writer, &decl.methods, write_function_decl);
}

fn read_trait_decl(reader: &mut WireReader<'_>) -> Result<TraitDecl, WireError> {
    Ok(TraitDecl {
        visibility: read_visibility(reader)?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, read_generic_param)?,
        methods: read_vec(reader, read_function_decl)?,
    })
}

fn write_impl_block(writer: &mut WireWriter, block: &ImplBlock) {
    write_vec(writer, &block.generics, write_generic_param);
    write_opt(writer, block.trait_ty.as_ref(), write_type_expr);
    write_type_expr(writer, &block.target);
    write_vec(writer, &block.where_clause, write_where_predicate);
    write_vec(writer, &block.methods, write_function_decl);
}

fn read_impl_block(reader: &mut WireReader<'_>) -> Result<ImplBlock, WireError> {
    Ok(ImplBlock {
        generics: read_vec(reader, read_generic_param)?,
        trait_ty: read_opt(reader, read_type_expr)?,
        target: read_type_expr(reader)?,
        where_clause: read_vec(reader, read_where_predicate)?,
        methods: read_vec(reader, read_function_decl)?,
    })
}

fn write_extend_block(writer: &mut WireWriter, block: &ExtendBlock) {
    write_vec(writer, &block.generics, write_generic_param);
    write_type_expr(writer, &block.target);
    write_vec(writer, &block.where_clause, write_where_predicate);
    write_vec(writer, &block.methods, write_function_decl);
}

fn read_extend_block(reader: &mut WireReader<'_>) -> Result<ExtendBlock, WireError> {
    Ok(ExtendBlock {
        generics: read_vec(reader, read_generic_param)?,
        target: read_type_expr(reader)?,
        where_clause: read_vec(reader, read_where_predicate)?,
        methods: read_vec(reader, read_function_decl)?,
    })
}

fn write_type_alias_decl(writer: &mut WireWriter, decl: &TypeAliasDecl) {
    write_visibility(writer, &decl.visibility);
    writer.bool(decl.is_opaque);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_type_expr(writer, &decl.ty);
}

fn read_type_alias_decl(reader: &mut WireReader<'_>) -> Result<TypeAliasDecl, WireError> {
    Ok(TypeAliasDecl {
        visibility: read_visibility(reader)?,
        is_opaque: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, read_generic_param)?,
        ty: read_type_expr(reader)?,
    })
}

fn write_extern_block(writer: &mut WireWriter, block: &ExternBlock) {
    write_visibility(writer, &block.visibility);
    writer.str(&block.abi);
    write_vec(writer, &block.functions, write_function_decl);
}

fn read_extern_block(reader: &mut WireReader<'_>) -> Result<ExternBlock, WireError> {
    Ok(ExternBlock {
        visibility: read_visibility(reader)?,
        abi: reader.str()?,
        functions: read_vec(reader, read_function_decl)?,
    })
}

fn write_block(writer: &mut WireWriter, block: &Block) {
    writer.span(block.span);
    write_vec(writer, &block.statements, write_stmt);
    write_opt(writer, block.tail.as_deref(), write_expr);
}

fn read_block(reader: &mut WireReader<'_>) -> Result<Block, WireError> {
    reader.enter()?;
    let result = read_block_inner(reader);
    reader.leave();
    result
}

fn read_block_inner(reader: &mut WireReader<'_>) -> Result<Block, WireError> {
    Ok(Block {
        span: reader.span()?,
        statements: read_vec(reader, read_stmt)?,
        tail: read_opt(reader, |reader| read_expr(reader).map(Box::new))?,
    })
}

fn write_stmt(writer: &mut WireWriter, stmt: &Stmt) {
    writer.span(stmt.span);
    match &stmt.kind {
        StmtKind::Let {
            mutable,
            pattern,
            ty,
            value,
        } => {
            writer.u8(STMT_LET);
            writer.bool(*mutable);
            write_pattern(writer, pattern);
            write_opt(writer, ty.as_ref(), write_type_expr);
            write_expr(writer, value);
        }
        StmtKind::Return(value) => {
            writer.u8(STMT_RETURN);
            write_opt(writer, value.as_ref(), write_expr);
        }
        StmtKind::Defer(expr) => {
            writer.u8(STMT_DEFER);
            write_expr(writer, expr);
        }
        StmtKind::Break => writer.u8(STMT_BREAK),
        StmtKind::Continue => writer.u8(STMT_CONTINUE),
        StmtKind::While { condition, body } => {
            writer.u8(STMT_WHILE);
            write_expr(writer, condition);
            write_block(writer, body);
        }
        StmtKind::Loop { body } => {
            writer.u8(STMT_LOOP);
            write_block(writer, body);
        }
        StmtKind::For {
            is_await,
            pattern,
            iterable,
            body,
        } => {
            writer.u8(STMT_FOR);
            writer.bool(*is_await);
            write_pattern(writer, pattern);
            write_expr(writer, iterable);
            write_block(writer, body);
        }
        StmtKind::Expr { expr, terminated } => {
            writer.u8(STMT_EXPR);
            write_expr(writer, expr);
            writer.bool(*terminated);
        }
    }
}

fn read_stmt(reader: &mut WireReader<'_>) -> Result<Stmt, WireError> {
    reader.enter()?;
    let result = read_stmt_inner(reader);
    reader.leave();
    result
}

fn read_stmt_inner(reader: &mut WireReader<'_>) -> Result<Stmt, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 9, "statement")? {
        STMT_LET => StmtKind::Let {
            mutable: reader.bool()?,
            pattern: read_pattern(reader)?,
            ty: read_opt(reader, read_type_expr)?,
            value: read_expr(reader)?,
        },
        STMT_RETURN => StmtKind::Return(read_opt(reader, read_expr)?),
        STMT_DEFER => StmtKind::Defer(read_expr(reader)?),
        STMT_BREAK => StmtKind::Break,
        STMT_CONTINUE => StmtKind::Continue,
        STMT_WHILE => StmtKind::While {
            condition: read_expr(reader)?,
            body: read_block(reader)?,
        },
        STMT_LOOP => StmtKind::Loop {
            body: read_block(reader)?,
        },
        STMT_FOR => StmtKind::For {
            is_await: reader.bool()?,
            pattern: read_pattern(reader)?,
            iterable: read_expr(reader)?,
            body: read_block(reader)?,
        },
        _ => StmtKind::Expr {
            expr: read_expr(reader)?,
            terminated: reader.bool()?,
        },
    };
    Ok(Stmt { span, kind })
}
// --- patterns -------------------------------------------------------------

fn write_pattern(writer: &mut WireWriter, pattern: &Pattern) {
    writer.span(pattern.span);
    match &pattern.kind {
        PatternKind::Name(name) => {
            writer.u8(PATTERN_NAME);
            writer.str(name);
        }
        PatternKind::Or(branches) => {
            writer.u8(PATTERN_OR);
            write_vec(writer, branches, write_pattern);
        }
        PatternKind::Tuple(items) => {
            writer.u8(PATTERN_TUPLE);
            write_vec(writer, items, write_pattern);
        }
        PatternKind::Array(items) => {
            writer.u8(PATTERN_ARRAY);
            write_vec(writer, items, write_pattern);
        }
        PatternKind::Path(path) => {
            writer.u8(PATTERN_PATH);
            write_path(writer, path);
        }
        PatternKind::TupleStruct { path, items } => {
            writer.u8(PATTERN_TUPLE_STRUCT);
            write_path(writer, path);
            write_vec(writer, items, write_pattern);
        }
        PatternKind::Struct {
            path,
            fields,
            has_rest,
        } => {
            writer.u8(PATTERN_STRUCT);
            write_path(writer, path);
            writer.bool(*has_rest);
            write_vec(writer, fields, write_pattern_field);
        }
        PatternKind::Integer(text) => {
            writer.u8(PATTERN_INTEGER);
            writer.str(text);
        }
        PatternKind::Range { start, end } => {
            writer.u8(PATTERN_RANGE);
            writer.opt_str(start.as_deref());
            writer.opt_str(end.as_deref());
        }
        PatternKind::String(text) => {
            writer.u8(PATTERN_STRING);
            writer.str(text);
        }
        PatternKind::Bool(value) => {
            writer.u8(PATTERN_BOOL);
            writer.bool(*value);
        }
        PatternKind::NoneLiteral => writer.u8(PATTERN_NONE),
        PatternKind::Wildcard => writer.u8(PATTERN_WILDCARD),
    }
}

fn read_pattern(reader: &mut WireReader<'_>) -> Result<Pattern, WireError> {
    reader.enter()?;
    let result = read_pattern_inner(reader);
    reader.leave();
    result
}

fn read_pattern_inner(reader: &mut WireReader<'_>) -> Result<Pattern, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 13, "pattern")? {
        PATTERN_NAME => PatternKind::Name(reader.str()?),
        PATTERN_OR => PatternKind::Or(read_vec(reader, read_pattern)?),
        PATTERN_TUPLE => PatternKind::Tuple(read_vec(reader, read_pattern)?),
        PATTERN_ARRAY => PatternKind::Array(read_vec(reader, read_pattern)?),
        PATTERN_PATH => PatternKind::Path(read_path(reader)?),
        PATTERN_TUPLE_STRUCT => PatternKind::TupleStruct {
            path: read_path(reader)?,
            items: read_vec(reader, read_pattern)?,
        },
        PATTERN_STRUCT => PatternKind::Struct {
            path: read_path(reader)?,
            has_rest: reader.bool()?,
            fields: read_vec(reader, read_pattern_field)?,
        },
        PATTERN_INTEGER => PatternKind::Integer(reader.str()?),
        PATTERN_RANGE => PatternKind::Range {
            start: reader.opt_str()?,
            end: reader.opt_str()?,
        },
        PATTERN_STRING => PatternKind::String(reader.str()?),
        PATTERN_BOOL => PatternKind::Bool(reader.bool()?),
        PATTERN_NONE => PatternKind::NoneLiteral,
        _ => PatternKind::Wildcard,
    };
    Ok(Pattern { span, kind })
}

fn write_pattern_field(writer: &mut WireWriter, field: &PatternField) {
    writer.str(&field.name);
    writer.span(field.name_span);
    write_opt(writer, field.pattern.as_deref(), write_pattern);
}

fn read_pattern_field(reader: &mut WireReader<'_>) -> Result<PatternField, WireError> {
    Ok(PatternField {
        name: reader.str()?,
        name_span: reader.span()?,
        pattern: read_opt(reader, |reader| read_pattern(reader).map(Box::new))?,
    })
}

// --- expressions ----------------------------------------------------------

fn write_expr(writer: &mut WireWriter, expr: &Expr) {
    writer.span(expr.span);
    match &expr.kind {
        ExprKind::Name(name) => {
            writer.u8(EXPR_NAME);
            writer.str(name);
        }
        ExprKind::Integer(text) => {
            writer.u8(EXPR_INTEGER);
            writer.str(text);
        }
        ExprKind::String { value, is_format } => {
            writer.u8(EXPR_STRING);
            writer.str(value);
            writer.bool(*is_format);
        }
        ExprKind::Bool(value) => {
            writer.u8(EXPR_BOOL);
            writer.bool(*value);
        }
        ExprKind::NoneLiteral => writer.u8(EXPR_NONE),
        ExprKind::Tuple(items) => {
            writer.u8(EXPR_TUPLE);
            write_vec(writer, items, write_expr);
        }
        ExprKind::Array(items) => {
            writer.u8(EXPR_ARRAY);
            write_vec(writer, items, write_expr);
        }
        ExprKind::RepeatArray {
            value,
            len,
            len_span,
        } => {
            writer.u8(EXPR_REPEAT_ARRAY);
            write_expr(writer, value);
            writer.str(len);
            writer.span(*len_span);
        }
        ExprKind::Block(block) => {
            writer.u8(EXPR_BLOCK);
            write_block(writer, block);
        }
        ExprKind::Unsafe(block) => {
            writer.u8(EXPR_UNSAFE);
            write_block(writer, block);
        }
        ExprKind::Go(expr) => {
            writer.u8(EXPR_GO);
            write_expr(writer, expr);
        }
        ExprKind::Scope(block) => {
            writer.u8(EXPR_SCOPE);
            write_block(writer, block);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            writer.u8(EXPR_IF);
            write_expr(writer, condition);
            write_block(writer, then_branch);
            write_opt(writer, else_branch.as_deref(), write_expr);
        }
        ExprKind::Match { value, arms } => {
            writer.u8(EXPR_MATCH);
            write_expr(writer, value);
            write_vec(writer, arms, write_match_arm);
        }
        ExprKind::Closure {
            is_move,
            params,
            body,
        } => {
            writer.u8(EXPR_CLOSURE);
            writer.bool(*is_move);
            write_vec(writer, params, write_closure_param);
            write_expr(writer, body);
        }
        ExprKind::Call { callee, args } => {
            writer.u8(EXPR_CALL);
            write_expr(writer, callee);
            write_vec(writer, args, write_call_arg);
        }
        ExprKind::Member {
            object,
            field,
            field_span,
        } => {
            writer.u8(EXPR_MEMBER);
            write_expr(writer, object);
            writer.str(field);
            writer.span(*field_span);
        }
        ExprKind::Bracket { target, items } => {
            writer.u8(EXPR_BRACKET);
            write_expr(writer, target);
            write_vec(writer, items, write_expr);
        }
        ExprKind::StructLiteral { path, fields } => {
            writer.u8(EXPR_STRUCT_LITERAL);
            write_path(writer, path);
            write_vec(writer, fields, write_struct_literal_field);
        }
        ExprKind::Binary { left, op, right } => {
            writer.u8(EXPR_BINARY);
            write_binary_op(writer, op);
            write_expr(writer, left);
            write_expr(writer, right);
        }
        ExprKind::Unary { op, expr } => {
            writer.u8(EXPR_UNARY);
            write_unary_op(writer, op);
            write_expr(writer, expr);
        }
        ExprKind::Question(expr) => {
            writer.u8(EXPR_QUESTION);
            write_expr(writer, expr);
        }
        ExprKind::Cast { expr, ty } => {
            writer.u8(EXPR_CAST);
            write_expr(writer, expr);
            write_type_expr(writer, ty);
        }
        ExprKind::SizeOf { ty, is_align } => {
            writer.u8(EXPR_SIZEOF);
            write_type_expr(writer, ty);
            writer.bool(*is_align);
        }
    }
}

fn read_expr(reader: &mut WireReader<'_>) -> Result<Expr, WireError> {
    reader.enter()?;
    let result = read_expr_inner(reader);
    reader.leave();
    result
}

fn read_expr_inner(reader: &mut WireReader<'_>) -> Result<Expr, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 24, "expression")? {
        EXPR_NAME => ExprKind::Name(reader.str()?),
        EXPR_INTEGER => ExprKind::Integer(reader.str()?),
        EXPR_STRING => ExprKind::String {
            value: reader.str()?,
            is_format: reader.bool()?,
        },
        EXPR_BOOL => ExprKind::Bool(reader.bool()?),
        EXPR_NONE => ExprKind::NoneLiteral,
        EXPR_TUPLE => ExprKind::Tuple(read_vec(reader, read_expr)?),
        EXPR_ARRAY => ExprKind::Array(read_vec(reader, read_expr)?),
        EXPR_REPEAT_ARRAY => ExprKind::RepeatArray {
            value: Box::new(read_expr(reader)?),
            len: reader.str()?,
            len_span: reader.span()?,
        },
        EXPR_BLOCK => ExprKind::Block(read_block(reader)?),
        EXPR_UNSAFE => ExprKind::Unsafe(read_block(reader)?),
        EXPR_GO => ExprKind::Go(Box::new(read_expr(reader)?)),
        EXPR_SCOPE => ExprKind::Scope(read_block(reader)?),
        EXPR_IF => ExprKind::If {
            condition: Box::new(read_expr(reader)?),
            then_branch: read_block(reader)?,
            else_branch: read_opt(reader, |reader| read_expr(reader).map(Box::new))?,
        },
        EXPR_MATCH => ExprKind::Match {
            value: Box::new(read_expr(reader)?),
            arms: read_vec(reader, read_match_arm)?,
        },
        EXPR_CLOSURE => ExprKind::Closure {
            is_move: reader.bool()?,
            params: read_vec(reader, read_closure_param)?,
            body: Box::new(read_expr(reader)?),
        },
        EXPR_CALL => ExprKind::Call {
            callee: Box::new(read_expr(reader)?),
            args: read_vec(reader, read_call_arg)?,
        },
        EXPR_MEMBER => ExprKind::Member {
            object: Box::new(read_expr(reader)?),
            field: reader.str()?,
            field_span: reader.span()?,
        },
        EXPR_BRACKET => ExprKind::Bracket {
            target: Box::new(read_expr(reader)?),
            items: read_vec(reader, read_expr)?,
        },
        EXPR_STRUCT_LITERAL => ExprKind::StructLiteral {
            path: read_path(reader)?,
            fields: read_vec(reader, read_struct_literal_field)?,
        },
        EXPR_BINARY => ExprKind::Binary {
            op: read_binary_op(reader)?,
            left: Box::new(read_expr(reader)?),
            right: Box::new(read_expr(reader)?),
        },
        EXPR_UNARY => ExprKind::Unary {
            op: read_unary_op(reader)?,
            expr: Box::new(read_expr(reader)?),
        },
        EXPR_QUESTION => ExprKind::Question(Box::new(read_expr(reader)?)),
        EXPR_CAST => ExprKind::Cast {
            expr: Box::new(read_expr(reader)?),
            ty: read_type_expr(reader)?,
        },
        _ => ExprKind::SizeOf {
            ty: read_type_expr(reader)?,
            is_align: reader.bool()?,
        },
    };
    Ok(Expr { span, kind })
}

fn write_match_arm(writer: &mut WireWriter, arm: &MatchArm) {
    write_pattern(writer, &arm.pattern);
    write_opt(writer, arm.guard.as_ref(), write_expr);
    write_expr(writer, &arm.body);
}

fn read_match_arm(reader: &mut WireReader<'_>) -> Result<MatchArm, WireError> {
    let pattern = read_pattern(reader)?;
    Ok(MatchArm {
        pattern,
        guard: read_opt(reader, read_expr)?,
        body: read_expr(reader)?,
    })
}

fn write_closure_param(writer: &mut WireWriter, param: &ClosureParam) {
    writer.str(&param.name);
    writer.span(param.span);
    write_opt(writer, param.ty.as_ref(), write_type_expr);
}

fn read_closure_param(reader: &mut WireReader<'_>) -> Result<ClosureParam, WireError> {
    Ok(ClosureParam {
        name: reader.str()?,
        span: reader.span()?,
        ty: read_opt(reader, read_type_expr)?,
    })
}

fn write_call_arg(writer: &mut WireWriter, arg: &CallArg) {
    match arg {
        CallArg::Positional(value) => {
            writer.u8(CALL_ARG_POSITIONAL);
            write_expr(writer, value);
        }
        CallArg::Named {
            name,
            name_span,
            value,
        } => {
            writer.u8(CALL_ARG_NAMED);
            writer.str(name);
            writer.span(*name_span);
            write_expr(writer, value);
        }
    }
}

fn read_call_arg(reader: &mut WireReader<'_>) -> Result<CallArg, WireError> {
    if read_tag(reader, 2, "call argument")? == CALL_ARG_POSITIONAL {
        return Ok(CallArg::Positional(read_expr(reader)?));
    }
    Ok(CallArg::Named {
        name: reader.str()?,
        name_span: reader.span()?,
        value: read_expr(reader)?,
    })
}

fn write_struct_literal_field(writer: &mut WireWriter, field: &StructLiteralField) {
    writer.str(&field.name);
    writer.span(field.name_span);
    write_opt(writer, field.value.as_ref(), write_expr);
}

fn read_struct_literal_field(
    reader: &mut WireReader<'_>,
) -> Result<StructLiteralField, WireError> {
    Ok(StructLiteralField {
        name: reader.str()?,
        name_span: reader.span()?,
        value: read_opt(reader, read_expr)?,
    })
}

// --- public entry points --------------------------------------------------

/// A decoded AST payload together with the source digest from its header.
#[derive(Clone, Debug, PartialEq)]
pub struct AstQfw {
    pub source_sha256: [u8; 32],
    pub module: Module,
}

/// Encode an AST module into a complete QFW file for the AST stage.
///
/// The encoding is deterministic and, together with [`decode_qfw`], the
/// [`ql_hir::wire`] codec, and the `ql-frontend-oracle` reference encoder,
/// defines the QFW 1 format described in the module docs.
pub fn ast_qfw_encode(module: &Module, source_sha256: [u8; 32]) -> Vec<u8> {
    let mut writer = WireWriter::new();
    writer.u16(AST_WIRE_VERSION);
    write_module(&mut writer, module);
    let payload = writer.into_bytes();
    encode_qfw(STAGE_AST, source_sha256, &payload)
}

/// Decode a complete QFW file of the AST stage.
pub fn ast_qfw_decode(bytes: &[u8]) -> Result<AstQfw, WireError> {
    let (header, payload) = decode_qfw(bytes, STAGE_AST)?;
    let mut reader = WireReader::new(payload);
    let version = reader.u16()?;
    if version != AST_WIRE_VERSION {
        return Err(reader.error(format!(
            "AST wire version {version} is not supported (expected {AST_WIRE_VERSION})"
        )));
    }
    let module = read_module(&mut reader)?;
    reader.finish()?;
    Ok(AstQfw {
        source_sha256: header.source_sha256,
        module,
    })
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
