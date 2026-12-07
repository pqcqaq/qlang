package std.hashmap

use std.option.Option as Option
use std.option.is_some as is_some
use std.option.unwrap as unwrap
use std.result.Result as Result
use std.string.String.{len, cell}

/// Why a map operation could not be carried out. `Grow` is the only
/// recoverable failure a map has: the bucket arrays could not be reallocated
/// (or the map handed in has no state block at all). A structurally corrupt
/// map is a program bug rather than a failure a caller can handle, so it has
/// no variant of its own. There is deliberately no `Error` type name: two
/// packages each exporting `Error` collide in the dependency bridge.
pub enum MapError {
    Grow,
}

impl MapError {
    /// 与其余 stdlib 错误枚举同一约定：0 是成功，每个变体一个稳定正整数。
    /// 目前只有 `Grow`，留着这个入口是为了让四个错误枚举可以用同一段
    /// 调用方代码处理，而不是让 `std.hashmap` 成为唯一的例外。
    pub fn code(&self) -> Int {
        return match self {
            MapError.Grow => 1,
        }
    }
}

// An associative container over raw heap blocks: open addressing (linear probing)
// with `Int` keys and `Int` values.
//
// The map is **concrete** rather than generic. That is a design choice, not a
// language requirement: a generic struct now crosses a package boundary and is
// usable there (measured 2026-12-04), so the concreteness buys a plainly
// callable API over the limits below rather than any missing capability.
//
// 1. A generic function body is copied into the consuming package by
//    substituting type parameters in its source text. That copy does carry the
//    package's `extern "c"` block and the calls the body makes to a private
//    helper (the helper is copied too), so generic code here may name
//    `malloc`/`free` or a private or public sibling alike; a TYPE a generic
//    body names still has to be `pub`, since the copy cannot resolve a
//    private one.
// 2. A generic struct crosses the boundary by value, so growing one returns a
//    new struct the caller has to re-bind; a concrete map is grown in place
//    through the state pointer it already holds.
// 3. Field access does not auto-deref a `*mut Struct`, and `&expr` is only
//    available on a local binding, so the state below is read into a local
//    `MapState`, changed, and written back through its pointer.
//
// Layout, per map:
//
//   keys   `*mut Int`  one slot per bucket, only read when the tag is used
//   values `*mut Int`  parallel to `keys`
//   tags   `*mut U8`   `0` empty, `1` used, `2` tombstone
//
// `capacity` is always a power of two, so `hash & mask` is the bucket. A
// tombstone keeps a probe run alive across a deletion and is reused by the next
// insert that walks over it. Growth happens once live entries plus tombstones
// reach 3/4 of the slots: the capacity doubles and every live entry is
// rehashed into the larger block.
//
// String keys ship as `MapStrInt` below. The reason a `String`-keyed map was
// once withheld is still the interesting part: copying a key means the map has
// to own the bytes, and this language has no destructor to free them for it.
// `MapStrInt` therefore states the ownership contract in its own header comment
// and keeps the release step explicit (`MapStrInt.free`), the same way every
// other stdlib container does. Generic `Map[K, V]` waits for `impl Drop`.

extern "c" {
    fn calloc(count: Int, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
    fn memcpy(destination: *mut U8, source: *const U8, bytes: Int) -> *mut U8
}

const TAG_EMPTY: U8 = 0

const TAG_USED: U8 = 1

const TAG_GONE: U8 = 2

const MIN_CAPACITY: Int = 8

// The bucket count doubles from `MIN_CAPACITY`, so a requested capacity
// above this bound would overflow the rounding loop into a negative number
// and spin forever. `2^60` buckets is far past any allocatable block, so a
// capacity above it is treated as "cannot build" rather than rounded.
const MAX_CAPACITY: Int = 0x1000000000000000

// Every mixing constant stays below `2^63` so the literal fits `Int`; `Int`
// multiplication wraps, which is exactly what a 64 bit mix wants.
const MIX_1: Int = 0x100000001b3

const MIX_2: Int = 0x51afd7ed558ccd

const MIX_3: Int = 0x2545f4914f6cdd1d

/// All mutable map state lives in one heap block, so the value the caller
/// holds is only that block's address and never goes stale across a growth.
pub struct MapState {
    capacity: Int,
    len: Int,
    tombstones: Int,
    keys: *mut Int,
    values: *mut Int,
    tags: *mut U8,
}

/// The caller's handle. Copying it copies the address, not the map.
pub struct MapIntInt {
    state: *mut MapState,
}

// --- allocation primitives -------------------------------------------------
// Concrete and one line each, mirroring `std.array`'s `vec_alloc` /
// `vec_release`: a container body should only ever call a concrete function.
// Byte sizes come from `sizeof`, which folds to a constant, so there are no
// per-type size helpers left to keep in step with the layout.

fn bytes_alloc_zeroed(count: Int, bytes: Int) -> *mut U8 {
    return unsafe {
        calloc(count, bytes)
    }
}

// --- hashing --------------------------------------------------------------

/// `>>` on `Int` is arithmetic: it copies the sign bit in, so `-1 >> 33` is
/// still `-1` and `-1 ^ (-1 >> 33)` is zero. A mix built on the bare
/// shift therefore sends every negative key to the same place — measured, as
/// `hash_int(-1) == hash_int(0)`. `>>` on `UInt` shifts zeroes in, so a
/// cast to `UInt`, a shift and a cast back is the logical shift. Measured
/// against the bit-twiddling version it replaced (2026-12-03: identical for
/// `0`, `1`, `-1`, `±123456789`, `0x7fffffff`, `INT_MIN`, each shifted by
/// 29, 32, 33 and 63).
fn shift_right_logical(value: Int, count: Int) -> Int {
    let unsigned_value: UInt = value as UInt
    let unsigned_count: UInt = count as UInt
    let shifted: UInt = unsigned_value >> unsigned_count
    return shifted as Int
}

/// A 64 bit integer mix (splitmix64 finalizer shape). Every step is a shift,
/// an `xor` and a multiply, so the whole thing stays in the language's own
/// `Int` arithmetic.
pub fn hash_int(value: Int) -> Int {
    var mixed: Int = value
    mixed = mixed ^ shift_right_logical(mixed, 33)
    mixed = mixed * MIX_1
    mixed = mixed ^ shift_right_logical(mixed, 29)
    mixed = mixed * MIX_2
    mixed = mixed ^ shift_right_logical(mixed, 32)
    mixed = mixed * MIX_3
    mixed = mixed ^ shift_right_logical(mixed, 33)
    return mixed
}

/// FNV-1a over a byte range, folded through the same mix as `hash_int` so
/// either kind of key lands under one bucket rule. `bytes` is the byte count,
/// not a terminator: a key may contain any byte, including `0`.
fn hash_bytes(cell: *const U8, bytes: Int) -> Int {
    var accumulator: Int = 0x1b3
    var index: Int = 0
    while index < bytes {
        let raw_byte: U8 = unsafe { *(cell + index) }
        let byte: Int = raw_byte as Int
        accumulator = accumulator ^ byte
        accumulator = accumulator * MIX_1
        index = index + 1
    }
    return hash_int(accumulator)
}

/// FNV-1a over the string's bytes, folded through the same mix as `hash_int`
/// so either kind of key lands under one bucket rule.
pub fn hash_string(text: String) -> Int {
    return hash_bytes(text.cell(), text.len())
}

fn bucket_of(key: Int, capacity: Int) -> Int {
    return hash_int(key) & capacity - 1
}

// --- state ----------------------------------------------------------------

fn slot_count(capacity: Int) -> Int {
    if capacity < MIN_CAPACITY {
        return MIN_CAPACITY
    }
    if capacity > MAX_CAPACITY {
        return 0
    }
    var rounded: Int = MIN_CAPACITY
    while rounded < capacity {
        rounded = rounded * 2
    }
    return rounded
}

/// Builds a map whose bucket count is a power of two of at least eight. A
/// failed allocation, or a capacity too large to represent, returns a map
/// whose state pointer is null, and every other function treats that as an
/// empty map rather than trapping. Every block that did succeed is released
/// on the way out.
pub fn map_new(capacity: Int) -> MapIntInt {
    let nothing: *mut MapState = none
    let wanted: Int = slot_count(capacity)
    if wanted < MIN_CAPACITY {
        return MapIntInt { state: nothing }
    }
    let state_raw: *mut U8 = bytes_alloc_zeroed(1, sizeof(MapState))
    if state_raw == none {
        return MapIntInt { state: nothing }
    }
    let keys_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if keys_raw == none {
        free(state_raw)
        return MapIntInt { state: nothing }
    }
    let values_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if values_raw == none {
        free(keys_raw)
        free(state_raw)
        return MapIntInt { state: nothing }
    }
    let tags_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(U8))
    if tags_raw == none {
        free(values_raw)
        free(keys_raw)
        free(state_raw)
        return MapIntInt { state: nothing }
    }
    let keys: *mut Int = keys_raw as *mut Int
    let values: *mut Int = values_raw as *mut Int
    let tags: *mut U8 = tags_raw
    let state: *mut MapState = state_raw as *mut MapState
    unsafe {
        (*state) = MapState { capacity: wanted, len: 0, tombstones: 0, keys: keys, values: values, tags: tags };
    }
    return MapIntInt { state: state }
}

fn map_valid(map: MapIntInt) -> Bool {
    let empty: *mut MapState = none
    return map.state != empty
}

pub fn map_len(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    return unsafe { (*map.state).len }
}

pub fn map_capacity(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    return unsafe { (*map.state).capacity }
}

pub fn map_is_empty(map: MapIntInt) -> Bool {
    return map_len(map) == 0
}

pub fn map_tombstones(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    return unsafe { (*map.state).tombstones }
}

// --- probing --------------------------------------------------------------
// Every walk below is a plain `while` over the mask, so a full table, a run of
// tombstones and a wrap-around at the end of the block are all the same code.

fn tag_at(state: MapState, slot: Int) -> U8 {
    let tags: *mut U8 = state.tags
    let cursor: *mut U8 = unsafe {
        tags + slot
    }
    return unsafe {
        *cursor
    }
}

fn key_at(state: MapState, slot: Int) -> Int {
    let keys: *mut Int = state.keys
    let cursor: *mut Int = unsafe {
        keys + slot
    }
    return unsafe {
        *cursor
    }
}

fn value_at(state: MapState, slot: Int) -> Int {
    let values: *mut Int = state.values
    let cursor: *mut Int = unsafe {
        values + slot
    }
    return unsafe {
        *cursor
    }
}

fn write_slot(state: MapState, slot: Int, key: Int, value: Int, tag: U8) -> Int {
    let keys: *mut Int = state.keys
    let values: *mut Int = state.values
    let tags: *mut U8 = state.tags
    let key_slot: *mut Int = unsafe {
        keys + slot
    }
    let value_slot: *mut Int = unsafe {
        values + slot
    }
    let tag_slot: *mut U8 = unsafe {
        tags + slot
    }
    unsafe {
        *key_slot = key;
        *value_slot = value;
        *tag_slot = tag;
    }
    return 0
}

/// The slot holding `key`, or `Option.None` when the key is absent. The
/// insert path uses its own walk (`probe_for_insert`) because it must also
/// report a reusable tombstone.
fn find_slot(state: MapState, key: Int) -> Option[Int] {
    let capacity: Int = state.capacity
    let mask: Int = capacity - 1
    var slot: Int = bucket_of(key, capacity)
    var steps: Int = 0
    while steps < capacity {
        let tag: U8 = tag_at(state, slot)
        if tag == TAG_EMPTY {
            return Option.None
        }
        if tag == TAG_USED {
            let stored: Int = key_at(state, slot)
            if stored == key {
                return Option.Some(slot)
            }
        }
        slot = slot + 1 & mask
        steps = steps + 1
    }
    return Option.None
}

/// The slot to write: the key's own slot when present, else the first
/// tombstone crossed, else the empty slot that ends the run, or `Option.None`
/// when the whole table is occupied (which the growth rule keeps unreachable,
/// so a caller may report it however it likes).
fn probe_for_insert(state: MapState, key: Int) -> Option[Int] {
    let capacity: Int = state.capacity
    let mask: Int = capacity - 1
    var slot: Int = bucket_of(key, capacity)
    var reusable: Int = 0
    var have_reusable: Bool = false
    var steps: Int = 0
    while steps < capacity {
        let tag: U8 = tag_at(state, slot)
        if tag == TAG_EMPTY {
            if have_reusable {
                return Option.Some(reusable)
            }
            return Option.Some(slot)
        }
        if tag == TAG_USED {
            let stored: Int = key_at(state, slot)
            if stored == key {
                return Option.Some(slot)
            }
        } else {
            if !have_reusable {
                reusable = slot
                have_reusable = true
            }
        }
        slot = slot + 1 & mask
        steps = steps + 1
    }
    if have_reusable {
        return Option.Some(reusable)
    }
    return Option.None
}

// --- growth ---------------------------------------------------------------

fn reinsert(target: MapState, old_keys: *mut Int, old_values: *mut Int, old_tags: *mut U8, old_capacity: Int) -> Int {
    var slot: Int = 0
    while slot < old_capacity {
        let tag_slot: *mut U8 = unsafe {
            old_tags + slot
        }
        let tag: U8 = unsafe {
            *tag_slot
        }
        if tag == TAG_USED {
            let key_slot: *mut Int = unsafe {
                old_keys + slot
            }
            let value_slot: *mut Int = unsafe {
                old_values + slot
            }
            let key: Int = unsafe {
                *key_slot
            }
            let value: Int = unsafe {
                *value_slot
            }
            let destination: Option[Int] = probe_for_insert(target, key)
            let written: Int = match destination {
                Option.Some(target_slot) => write_slot(target, target_slot, key, value, TAG_USED),
                Option.None => 0,
            }
        }
        slot = slot + 1
    }
    return 0
}

/// Doubles the bucket count and rehashes every live entry. A failed allocation
/// leaves the map untouched and reports `1`.
fn grow(map: MapIntInt) -> Int {
    let state: MapState = unsafe { (*map.state) }
    let old_capacity: Int = state.capacity
    let old_keys: *mut Int = state.keys
    let old_values: *mut Int = state.values
    let old_tags: *mut U8 = state.tags
    let wanted: Int = old_capacity * 2
    let fresh_keys_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if fresh_keys_raw == none {
        return 1
    }
    let fresh_keys: *mut Int = fresh_keys_raw as *mut Int
    let fresh_values_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if fresh_values_raw == none {
        free(fresh_keys_raw)
        return 1
    }
    let fresh_values: *mut Int = fresh_values_raw as *mut Int
    let fresh_tags: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(U8))
    if fresh_tags == none {
        free(fresh_keys_raw)
        free(fresh_values_raw)
        return 1
    }
    let fresh: MapState = MapState { capacity: wanted, len: state.len, tombstones: 0, keys: fresh_keys, values: fresh_values, tags: fresh_tags }
    unsafe {
        (*map.state) = fresh;
    }
    reinsert(fresh, old_keys, old_values, old_tags, old_capacity)
    free(old_keys as *mut U8)
    free(old_values as *mut U8)
    free(old_tags)
    return 0
}

// --- public map operations ------------------------------------------------

/// `Ok(true)` when the key was new, `Ok(false)` when an existing entry was
/// overwritten, `Err(MapError.Grow)` when the map could not grow.
pub fn map_insert(map: MapIntInt, key: Int, value: Int) -> Result[Bool, MapError] {
    if !map_valid(map) {
        return Result.Err(MapError.Grow)
    }
    let state: MapState = unsafe { (*map.state) }
    // Grow once live entries plus tombstones reach 3/4 of the buckets, so a
    // probe run can never fill the block.
    let occupied: Int = state.len + state.tombstones
    if (occupied + 1) * 4 >= state.capacity * 3 {
        let grown: Int = grow(map)
        if grown != 0 {
            return Result.Err(MapError.Grow)
        }
    }
    let current: MapState = unsafe { (*map.state) }
    let found: Option[Int] = probe_for_insert(current, key)
    if !is_some(found) {
        return Result.Err(MapError.Grow)
    }
    let slot: Int = unwrap(found)
    let tag: U8 = tag_at(current, slot)
    write_slot(current, slot, key, value, TAG_USED)
    if tag == TAG_USED {
        return Result.Ok(false)
    }
    let replaced: MapState = MapState { capacity: current.capacity, len: current.len + 1, tombstones: current.tombstones, keys: current.keys, values: current.values, tags: current.tags }
    if tag == TAG_GONE {
        let reused: MapState = MapState { capacity: current.capacity, len: current.len + 1, tombstones: current.tombstones - 1, keys: current.keys, values: current.values, tags: current.tags }
        unsafe {
            (*map.state) = reused;
        }
        return Result.Ok(true)
    }
    unsafe {
        (*map.state) = replaced;
    }
    return Result.Ok(true)
}

/// Reading a missing key answers `Option.None`, so a stored value and an
/// absent one can never be confused. The old `fallback` parameter is gone:
/// it let a caller choose the answer for "not there", which is the shape
/// `docs/design/stdlib-api.md` rule 5 retires.
pub fn map_get(map: MapIntInt, key: Int) -> Option[Int] {
    if !map_valid(map) {
        return Option.None
    }
    let state: MapState = unsafe { (*map.state) }
    let slot: Option[Int] = find_slot(state, key)
    return match slot {
        Option.Some(found) => Option.Some(value_at(state, found)),
        Option.None => Option.None,
    }
}

pub fn map_contains(map: MapIntInt, key: Int) -> Bool {
    if !map_valid(map) {
        return false
    }
    let state: MapState = unsafe { (*map.state) }
    let slot: Option[Int] = find_slot(state, key)
    return match slot {
        Option.Some(found) => true,
        Option.None => false,
    }
}

/// `true` when the key was removed, `false` when it was absent. The slot
/// becomes a tombstone rather than an empty slot, so a probe run that walked
/// past it keeps looking, and the next insert may reuse it.
pub fn map_remove(map: MapIntInt, key: Int) -> Bool {
    if !map_valid(map) {
        return false
    }
    let state: MapState = unsafe { (*map.state) }
    let found: Option[Int] = find_slot(state, key)
    if !is_some(found) {
        return false
    }
    let slot: Int = unwrap(found)
    write_slot(state, slot, 0, 0, TAG_GONE)
    let replacement: MapState = MapState { capacity: state.capacity, len: state.len - 1, tombstones: state.tombstones + 1, keys: state.keys, values: state.values, tags: state.tags }
    unsafe {
        (*map.state) = replacement;
    }
    return true
}

// --- inspection -----------------------------------------------------------
// Iteration is "walk `0 .. map_capacity(map)` and keep the slots whose
// `map_slot_used` holds". This is also what lets a test observe collisions.

pub fn map_slot_used(map: MapIntInt, slot: Int) -> Bool {
    if !map_valid(map) {
        return false
    }
    let state: MapState = unsafe { (*map.state) }
    if slot < 0 {
        return false
    }
    if slot >= state.capacity {
        return false
    }
    let tag: U8 = tag_at(state, slot)
    return tag == TAG_USED
}

pub fn map_slot_key(map: MapIntInt, slot: Int) -> Option[Int] {
    if !map_slot_used(map, slot) {
        return Option.None
    }
    return Option.Some(key_at(unsafe { (*map.state) }, slot))
}

pub fn map_slot_value(map: MapIntInt, slot: Int) -> Option[Int] {
    if !map_slot_used(map, slot) {
        return Option.None
    }
    return Option.Some(value_at(unsafe { (*map.state) }, slot))
}

/// Counts the occupied slots; a consistent map reports the same number as
/// `map_len`.
pub fn map_occupied(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    let state: MapState = unsafe { (*map.state) }
    var occupied: Int = 0
    var slot: Int = 0
    while slot < state.capacity {
        let tag: U8 = tag_at(state, slot)
        if tag == TAG_USED {
            occupied = occupied + 1
        }
        slot = slot + 1
    }
    return occupied
}

/// Releases every block the map owns. A null map owns nothing.
fn release_state(map: MapIntInt) {
    if !map_valid(map) {
        return
    }
    let state: MapState = unsafe { (*map.state) }
    let keys: *mut Int = state.keys
    let values: *mut Int = state.values
    let tags: *mut U8 = state.tags
    let raw: *mut MapState = map.state
    free(keys as *mut U8)
    free(values as *mut U8)
    free(tags)
    free(raw as *mut U8)
}

impl MapIntInt {
    /// Releases the map. `move self` is what makes this safe to call exactly
    /// once: the binding is consumed, so a second `free` on the same binding
    /// is a compile error ("used after move") rather than a double `free` of
    /// the same four blocks.
    pub fn free(move self) -> Int {
        release_state(self)
        return 0
    }
}

// --- String keys: `MapStrInt` ---------------------------------------------
//
// A symbol table / string-keyed container for front ends: `String` keys in,
// `Int` values out. Same open addressing, tombstone and growth rules as
// `MapIntInt`; the difference is what a key is and who owns it.
//
// Key ownership — the contract this type exists to state:
//
// - `insert` COPIES the key's bytes into an arena the map owns. The caller
//   keeps its own `String`: it may be released, overwritten or reused the
//   moment `insert` returns. The map never aliases caller memory, so no key
//   can dangle and there is no lifetime parameter to thread.
// - The map is the only owner of the copies. A caller never frees a key; one
//   `MapStrInt.free` releases the arena, the four bucket arrays and the state
//   block. Forgetting `free` leaks the whole map, like `MapIntInt`.
// - `remove` tombstones the slot and drops the key from the map's namespace;
//   its bytes stay in the arena until `free`, because the arena is allocated
//   in one growing block. A symbol table frees once, so this is the cheap
//   choice; the retained bytes are visible in capacity growth only, never in
//   `len`.
// - Copying the handle copies the address, not the map (same as `MapIntInt`):
//   `free(move self)` consumes the binding, so a second `free` on the same
//   binding is a compile error. Two copies freed after each other is the same
//   unchecked double free `MapIntInt` documents.
//
// Why not borrow the caller's buffer? With no lifetime or borrow syntax there
// is nothing that stops the caller from releasing the key while the map still
// points at it, so a borrowed key would be an unsound default. Copying costs
// an arena write per new key and buys a container that is sound today; when
// `impl Drop` lands the arena becomes droppable and `free` can retire.
//
// Why not a hash-only table? Collisions are real at the sizes a front end
// reaches, so a lookup would eventually answer for a different name. Byte
// comparison is the table's correctness, not an optimisation.
//
// Layout differs from `MapIntInt` by storing a byte offset/length per slot
// instead of the key value, plus the arena itself:
//
//   offsets  `*mut Int`  byte offset of the key in `arena`
//   lengths  `*mut Int`  byte count of the key
//   values   `*mut Int`  parallel to `offsets`
//   tags     `*mut U8`   `0` empty, `1` used, `2` tombstone
//   arena    `*mut U8`   the copied key bytes, grown by `realloc`

const MIN_ARENA_CAPACITY: Int = 64

/// Mutable string-map state, in one heap block like `MapState`.
pub struct MapStrState {
    capacity: Int,
    len: Int,
    tombstones: Int,
    offsets: *mut Int,
    lengths: *mut Int,
    values: *mut Int,
    tags: *mut U8,
    arena: *mut U8,
    arena_len: Int,
    arena_capacity: Int,
}

/// The caller's handle to a string-keyed map. Copying it copies the address,
/// not the map.
pub struct MapStrInt {
    state: *mut MapStrState,
}

fn str_tag_at(state: MapStrState, slot: Int) -> U8 {
    let tags: *mut U8 = state.tags
    let cursor: *mut U8 = unsafe {
        tags + slot
    }
    return unsafe {
        *cursor
    }
}

fn str_offset_at(state: MapStrState, slot: Int) -> Int {
    let offsets: *mut Int = state.offsets
    let cursor: *mut Int = unsafe {
        offsets + slot
    }
    return unsafe {
        *cursor
    }
}

fn str_length_at(state: MapStrState, slot: Int) -> Int {
    let lengths: *mut Int = state.lengths
    let cursor: *mut Int = unsafe {
        lengths + slot
    }
    return unsafe {
        *cursor
    }
}

fn str_value_at(state: MapStrState, slot: Int) -> Int {
    let values: *mut Int = state.values
    let cursor: *mut Int = unsafe {
        values + slot
    }
    return unsafe {
        *cursor
    }
}

fn str_write_slot(state: MapStrState, slot: Int, offset: Int, length: Int, value: Int, tag: U8) -> Int {
    let offsets: *mut Int = state.offsets
    let lengths: *mut Int = state.lengths
    let values: *mut Int = state.values
    let tags: *mut U8 = state.tags
    let offset_slot: *mut Int = unsafe {
        offsets + slot
    }
    let length_slot: *mut Int = unsafe {
        lengths + slot
    }
    let value_slot: *mut Int = unsafe {
        values + slot
    }
    let tag_slot: *mut U8 = unsafe {
        tags + slot
    }
    unsafe {
        *offset_slot = offset;
        *length_slot = length;
        *value_slot = value;
        *tag_slot = tag;
    }
    return 0
}

fn str_write_value(state: MapStrState, slot: Int, value: Int) -> Int {
    let values: *mut Int = state.values
    let value_slot: *mut Int = unsafe {
        values + slot
    }
    unsafe {
        *value_slot = value;
    }
    return 0
}

/// Address of the byte at `offset` inside the arena. Only meaningful for a
/// used slot (or for a byte range just appended).
fn str_address_at(state: MapStrState, offset: Int) -> *const U8 {
    let arena: *mut U8 = state.arena
    let cursor: *mut U8 = unsafe {
        arena + offset
    }
    return cursor as *const U8
}

/// Byte-for-byte key equality. Lengths are compared first, so the byte loop
/// only runs for keys of the same size. A byte loop rather than `memcmp` keeps
/// the comparison free of the C `int` return convention (the string package
/// documents why it does not call `memcmp`).
fn str_key_equals(state: MapStrState, slot: Int, cell: *const U8, bytes: Int) -> Bool {
    if str_length_at(state, slot) != bytes {
        return false
    }
    let stored: *const U8 = str_address_at(state, str_offset_at(state, slot))
    var index: Int = 0
    while index < bytes {
        let left: U8 = unsafe {
            *(stored + index)
        }
        let right: U8 = unsafe {
            *(cell + index)
        }
        if left != right {
            return false
        }
        index = index + 1
    }
    return true
}

/// The slot holding the key whose hash and bytes are given, or `Option.None`.
fn str_find_slot(state: MapStrState, hash: Int, cell: *const U8, bytes: Int) -> Option[Int] {
    let capacity: Int = state.capacity
    let mask: Int = capacity - 1
    var slot: Int = hash & mask
    var steps: Int = 0
    while steps < capacity {
        let tag: U8 = str_tag_at(state, slot)
        if tag == TAG_EMPTY {
            return Option.None
        }
        if tag == TAG_USED {
            if str_key_equals(state, slot, cell, bytes) {
                return Option.Some(slot)
            }
        }
        slot = slot + 1 & mask
        steps = steps + 1
    }
    return Option.None
}

/// The slot to write for the given key: its own slot when present, else the
/// first tombstone crossed, else the empty slot that ends the run.
fn str_probe_for_insert(state: MapStrState, hash: Int, cell: *const U8, bytes: Int) -> Option[Int] {
    let capacity: Int = state.capacity
    let mask: Int = capacity - 1
    var slot: Int = hash & mask
    var reusable: Int = 0
    var have_reusable: Bool = false
    var steps: Int = 0
    while steps < capacity {
        let tag: U8 = str_tag_at(state, slot)
        if tag == TAG_EMPTY {
            if have_reusable {
                return Option.Some(reusable)
            }
            return Option.Some(slot)
        }
        if tag == TAG_USED {
            if str_key_equals(state, slot, cell, bytes) {
                return Option.Some(slot)
            }
        } else {
            if !have_reusable {
                reusable = slot
                have_reusable = true
            }
        }
        slot = slot + 1 & mask
        steps = steps + 1
    }
    if have_reusable {
        return Option.Some(reusable)
    }
    return Option.None
}

/// Builds an empty string map with at least eight buckets. A failed allocation
/// or an unrepresentable capacity yields a null-state map that every operation
/// treats as empty, releasing the blocks that did succeed.
fn str_state_new(capacity: Int) -> MapStrInt {
    let nothing: *mut MapStrState = none
    let wanted: Int = slot_count(capacity)
    if wanted < MIN_CAPACITY {
        return MapStrInt { state: nothing }
    }
    let state_raw: *mut U8 = bytes_alloc_zeroed(1, sizeof(MapStrState))
    if state_raw == none {
        return MapStrInt { state: nothing }
    }
    let offsets_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if offsets_raw == none {
        free(state_raw)
        return MapStrInt { state: nothing }
    }
    let lengths_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if lengths_raw == none {
        free(offsets_raw)
        free(state_raw)
        return MapStrInt { state: nothing }
    }
    let values_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if values_raw == none {
        free(lengths_raw)
        free(offsets_raw)
        free(state_raw)
        return MapStrInt { state: nothing }
    }
    let tags_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(U8))
    if tags_raw == none {
        free(values_raw)
        free(lengths_raw)
        free(offsets_raw)
        free(state_raw)
        return MapStrInt { state: nothing }
    }
    let offsets: *mut Int = offsets_raw as *mut Int
    let lengths: *mut Int = lengths_raw as *mut Int
    let values: *mut Int = values_raw as *mut Int
    let arena: *mut U8 = none
    let state: *mut MapStrState = state_raw as *mut MapStrState
    unsafe {
        (*state) = MapStrState { capacity: wanted, len: 0, tombstones: 0, offsets: offsets, lengths: lengths, values: values, tags: tags_raw, arena: arena, arena_len: 0, arena_capacity: 0 };
    }
    return MapStrInt { state: state }
}

/// Copies `bytes` from `cell` onto the end of the arena and returns where the
/// copy starts. The arena grows by doubling from `MIN_ARENA_CAPACITY`; a failed
/// `realloc` leaves the map intact and answers `Option.None`.
fn str_append(map: MapStrInt, cell: *const U8, bytes: Int) -> Option[Int] {
    let state: MapStrState = unsafe { (*map.state) }
    let needed: Int = state.arena_len + bytes
    var arena: *mut U8 = state.arena
    var arena_capacity: Int = state.arena_capacity
    if needed > arena_capacity {
        var wanted: Int = arena_capacity
        if wanted < MIN_ARENA_CAPACITY {
            wanted = MIN_ARENA_CAPACITY
        }
        while wanted < needed {
            wanted = wanted * 2
        }
        let grown: *mut U8 = unsafe {
            realloc(arena, wanted)
        }
        if grown == none {
            return Option.None
        }
        arena = grown
        arena_capacity = wanted
    }
    let offset: Int = state.arena_len
    if bytes > 0 {
        unsafe {
            memcpy(arena + offset, cell, bytes);
        }
    }
    let next: MapStrState = MapStrState { capacity: state.capacity, len: state.len, tombstones: state.tombstones, offsets: state.offsets, lengths: state.lengths, values: state.values, tags: state.tags, arena: arena, arena_len: offset + bytes, arena_capacity: arena_capacity }
    unsafe {
        (*map.state) = next;
    }
    return Option.Some(offset)
}

/// Rehashes every used slot of the old arrays into `target`. The arena does
/// not move during a growth, so each key's hash is recomputed from its bytes.
fn str_reinsert(target: MapStrState, old_offsets: *mut Int, old_lengths: *mut Int, old_values: *mut Int, old_tags: *mut U8, old_capacity: Int) -> Int {
    var slot: Int = 0
    while slot < old_capacity {
        let tag_slot: *mut U8 = unsafe {
            old_tags + slot
        }
        let tag: U8 = unsafe {
            *tag_slot
        }
        if tag == TAG_USED {
            let offset: Int = unsafe {
                *(old_offsets + slot)
            }
            let length: Int = unsafe {
                *(old_lengths + slot)
            }
            let value: Int = unsafe {
                *(old_values + slot)
            }
            let cell: *const U8 = str_address_at(target, offset)
            let hash: Int = hash_bytes(cell, length)
            let destination: Option[Int] = str_probe_for_insert(target, hash, cell, length)
            let written: Int = match destination {
                Option.Some(target_slot) => str_write_slot(target, target_slot, offset, length, value, TAG_USED),
                Option.None => 0,
            }
        }
        slot = slot + 1
    }
    return 0
}

/// Doubles the bucket count and rehashes every live key. A failed allocation
/// leaves the map untouched and reports `1`.
fn str_grow(map: MapStrInt) -> Int {
    let state: MapStrState = unsafe { (*map.state) }
    let old_capacity: Int = state.capacity
    let old_offsets: *mut Int = state.offsets
    let old_lengths: *mut Int = state.lengths
    let old_values: *mut Int = state.values
    let old_tags: *mut U8 = state.tags
    let wanted: Int = old_capacity * 2
    let fresh_offsets_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if fresh_offsets_raw == none {
        return 1
    }
    let fresh_lengths_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if fresh_lengths_raw == none {
        free(fresh_offsets_raw)
        return 1
    }
    let fresh_values_raw: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(Int))
    if fresh_values_raw == none {
        free(fresh_lengths_raw)
        free(fresh_offsets_raw)
        return 1
    }
    let fresh_tags: *mut U8 = bytes_alloc_zeroed(wanted, sizeof(U8))
    if fresh_tags == none {
        free(fresh_values_raw)
        free(fresh_lengths_raw)
        free(fresh_offsets_raw)
        return 1
    }
    let fresh: MapStrState = MapStrState { capacity: wanted, len: state.len, tombstones: 0, offsets: fresh_offsets_raw as *mut Int, lengths: fresh_lengths_raw as *mut Int, values: fresh_values_raw as *mut Int, tags: fresh_tags, arena: state.arena, arena_len: state.arena_len, arena_capacity: state.arena_capacity }
    unsafe {
        (*map.state) = fresh;
    }
    str_reinsert(fresh, old_offsets, old_lengths, old_values, old_tags, old_capacity)
    free(old_offsets as *mut U8)
    free(old_lengths as *mut U8)
    free(old_values as *mut U8)
    free(old_tags)
    return 0
}

impl MapStrInt {
    /// Builds a string-keyed map with room for at least `capacity` keys. Call
    /// `free` once the map is no longer needed.
    pub fn new(capacity: Int) -> MapStrInt {
        return str_state_new(capacity)
    }

    /// Stores `value` under `key`, copying the key's bytes into the map.
    /// `Ok(true)` when the key was new, `Ok(false)` when an existing entry was
    /// overwritten, `Err(MapError.Grow)` when the table or the key arena could
    /// not grow. The caller's `String` is untouched and may be released as soon
    /// as this returns.
    pub fn insert(&self, key: String, value: Int) -> Result[Bool, MapError] {
        let empty: *mut MapStrState = none
        let state_raw: *mut MapStrState = self.state
        if state_raw == empty {
            return Result.Err(MapError.Grow)
        }
        let state: MapStrState = unsafe { (*state_raw) }
        let occupied: Int = state.len + state.tombstones
        if (occupied + 1) * 4 >= state.capacity * 3 {
            let grown: Int = str_grow(self)
            if grown != 0 {
                return Result.Err(MapError.Grow)
            }
        }
        let current: MapStrState = unsafe { (*state_raw) }
        let cell: *const U8 = key.cell()
        let bytes: Int = key.len()
        let hash: Int = hash_bytes(cell, bytes)
        let found: Option[Int] = str_probe_for_insert(current, hash, cell, bytes)
        if !is_some(found) {
            return Result.Err(MapError.Grow)
        }
        let slot: Int = unwrap(found)
        let tag: U8 = str_tag_at(current, slot)
        if tag == TAG_USED {
            str_write_value(current, slot, value)
            return Result.Ok(false)
        }
        let appended: Option[Int] = str_append(self, cell, bytes)
        if !is_some(appended) {
            return Result.Err(MapError.Grow)
        }
        let offset: Int = unwrap(appended)
        let after: MapStrState = unsafe { (*state_raw) }
        str_write_slot(after, slot, offset, bytes, value, TAG_USED)
        var tombstones: Int = after.tombstones
        if tag == TAG_GONE {
            tombstones = tombstones - 1
        }
        let next: MapStrState = MapStrState { capacity: after.capacity, len: after.len + 1, tombstones: tombstones, offsets: after.offsets, lengths: after.lengths, values: after.values, tags: after.tags, arena: after.arena, arena_len: after.arena_len, arena_capacity: after.arena_capacity }
        unsafe {
            (*state_raw) = next;
        }
        return Result.Ok(true)
    }

    /// The value stored under `key`, or `Option.None` when the key is absent.
    /// Comparison is byte-for-byte, so keys that collide under the hash still
    /// answer correctly.
    pub fn get(&self, key: String) -> Option[Int] {
        let empty: *mut MapStrState = none
        if self.state == empty {
            return Option.None
        }
        let state: MapStrState = unsafe { (*self.state) }
        let cell: *const U8 = key.cell()
        let bytes: Int = key.len()
        let found: Option[Int] = str_find_slot(state, hash_bytes(cell, bytes), cell, bytes)
        return match found {
            Option.Some(slot) => Option.Some(str_value_at(state, slot)),
            Option.None => Option.None,
        }
    }

    /// Removes `key`, answering `true` when it was present. The slot becomes a
    /// tombstone; the key's bytes stay in the arena until `free`.
    pub fn remove(&self, key: String) -> Bool {
        let empty: *mut MapStrState = none
        if self.state == empty {
            return false
        }
        let state: MapStrState = unsafe { (*self.state) }
        let cell: *const U8 = key.cell()
        let bytes: Int = key.len()
        let found: Option[Int] = str_find_slot(state, hash_bytes(cell, bytes), cell, bytes)
        if !is_some(found) {
            return false
        }
        let slot: Int = unwrap(found)
        str_write_slot(state, slot, 0, 0, 0, TAG_GONE)
        let next: MapStrState = MapStrState { capacity: state.capacity, len: state.len - 1, tombstones: state.tombstones + 1, offsets: state.offsets, lengths: state.lengths, values: state.values, tags: state.tags, arena: state.arena, arena_len: state.arena_len, arena_capacity: state.arena_capacity }
        unsafe {
            (*self.state) = next;
        }
        return true
    }

    /// Number of keys currently in the map.
    pub fn len(&self) -> Int {
        let empty: *mut MapStrState = none
        if self.state == empty {
            return 0
        }
        return unsafe { (*self.state).len }
    }

    /// Whether the map holds no keys.
    pub fn is_empty(&self) -> Bool {
        return self.len() == 0
    }

    /// Releases the bucket arrays, the key arena and the state block. `move
    /// self` makes this safe to call exactly once: a second `free` on the same
    /// binding is a compile error rather than a double `free`.
    pub fn free(move self) -> Int {
        let empty: *mut MapStrState = none
        if self.state == empty {
            return 0
        }
        let state: MapStrState = unsafe { (*self.state) }
        let offsets: *mut Int = state.offsets
        let lengths: *mut Int = state.lengths
        let values: *mut Int = state.values
        let tags: *mut U8 = state.tags
        let arena: *mut U8 = state.arena
        let raw: *mut MapStrState = self.state
        free(offsets as *mut U8)
        free(lengths as *mut U8)
        free(values as *mut U8)
        free(tags)
        if arena != none {
            free(arena)
        }
        free(raw as *mut U8)
        return 0
    }
}

// --- generic map: HashMap[K, V] -------------------------------------------
// `HashMap[K, V]` is a flat, generic container with no destructors of its own:
// like `Vec[T]`, it frees what it owns inside `free(move self)` and inside the
// operations that replace or hand an element back. Four things make the generic
// body work at all:
//
// 1. It owns its raw blocks as three byte arrays (`tags`, `keys`, `values`),
//    allocated with `sizeof(K)` / `sizeof(V)`, instead of a typed state struct.
//    A typed `*mut State[K, V]` field would be a key type the copy cannot
//    resolve in another package; byte blocks and `sizeof` cross cleanly.
// 2. Keys are hashed and compared through callable fields the caller supplies,
//    `hash_key: (K) -> Int` and `keys_equal: (K, K) -> Bool`, so no trait or
//    generic equality operator has to exist in the language.
// 3. Disposal is also a caller-supplied hook. The language forbids
//    `impl Drop for String` and has no generic `impl Drop for Container[T]`, so
//    a generic body cannot rely on a destructor to release heap elements. The
//    two release hooks `release_key: (K) -> Int` and `release_value: (V) -> Int`
//    are called on overwrite / remove / clear / free, which is the only sound
//    way to own `String` elements in a generic container today.
// 4. Every helper is inlined: a generic body that calls a private package
//    function or names a package `const` cannot resolve in a consuming package.
//    Tags are therefore the plain literals 0/1/2 and every allocation goes
//    through the package's public, concrete wrappers below.
//
// Ownership contract, the same one every stdlib container states:
// - `insert` takes ownership of `key` and `value` on success (status 0/1). The
//   caller must not free or use a heap key/value after insert; the map disposes
//   of them through `release_key` / `release_value`.
// - `get` / `contains` borrow the key: the caller keeps ownership and must
//   still free its own heap key (`String`).
// - `remove` drops the stored key through `release_key` and hands the value's
//   ownership back as `Option.V`; the caller disposes of that value.
// - `clear` / `free(move self)` run both release hooks for every live entry,
//   then `free` releases the blocks.
// - `hash_key`, `keys_equal` must read their arguments and never drop them: the
//   map keeps the stored key alive across every call. `release_*` must free
//   exactly what the corresponding insert handed over, and return a status.
// - K and V must be copyable types (no `impl Drop`): a type with a destructor
//   loses copy semantics, so the map cannot move it through raw slots. Callers
//   that need such a resource free it through the release hooks instead.
//
// Tags: 0 empty (probe run ends), 1 used (holds a live entry), 2 gone
// (tombstone; the slot is reused on the next insert). A probe run survives
// tombstones up to the next empty slot, so deletion never shifts any entry.
//
// Error codes for `insert`: 0 new entry, 1 overwritten entry, -1 invalid
// handle, -2 growth allocation failed (the map is unchanged and usable).

/// Content equality for `String` keys, the module-provided counterpart to
/// `hash_string`, so a `HashMap[String, V]` can be built without writing one.
pub fn string_equals(left: String, right: String) -> Bool {
    return left == right
}

/// Concrete allocation wrappers: a generic body may only call a concrete
/// function of its own package, and the consumer reaches these through the
/// dependency import bridge.
pub fn hashmap_alloc_zeroed(count: Int, bytes: Int) -> *mut U8 {
    return bytes_alloc_zeroed(count, bytes)
}

pub fn hashmap_release(block: *mut U8) -> Int {
    let empty: *mut U8 = none
    if block == empty {
        return 0
    }
    unsafe {
        free(block);
    }
    return 0
}

/// The caller's handle. Copying it copies the addresses and the hooks, never
/// the entries.
pub struct HashMap[K, V] {
    tags: *mut U8,
    keys: *mut U8,
    values: *mut U8,
    length: Int,
    slots: Int,
    gone: Int,
    hash_key: (K) -> Int,
    keys_equal: (K, K) -> Bool,
    release_key: (K) -> Int,
    release_value: (V) -> Int,
}

impl[K, V] HashMap[K, V] {
    /// A map with room for `capacity` entries, rounded up to a power of two
    /// that is at least `MIN_CAPACITY`. A failed allocation returns an invalid
    /// handle (`is_valid` false) with the hooks already stored.
    pub fn new(capacity: Int, hash_key: (K) -> Int, keys_equal: (K, K) -> Bool, release_key: (K) -> Int, release_value: (V) -> Int) -> HashMap[K, V] {
        let empty_block: *mut U8 = none
        var wanted: Int = capacity
        if wanted < 8 {
            wanted = 8
        }
        if wanted > 1152921504606846976 {
            return HashMap {
                tags: empty_block,
                keys: empty_block,
                values: empty_block,
                length: 0,
                slots: 0,
                gone: 0,
                hash_key: hash_key,
                keys_equal: keys_equal,
                release_key: release_key,
                release_value: release_value,
            }
        }
        var slots: Int = 8
        while slots < wanted {
            slots = slots * 2
        }
        let tags: *mut U8 = hashmap_alloc_zeroed(slots, 1)
        if tags == empty_block {
            return HashMap {
                tags: empty_block,
                keys: empty_block,
                values: empty_block,
                length: 0,
                slots: 0,
                gone: 0,
                hash_key: hash_key,
                keys_equal: keys_equal,
                release_key: release_key,
                release_value: release_value,
            }
        }
        let keys: *mut U8 = hashmap_alloc_zeroed(slots, sizeof(K))
        if keys == empty_block {
            hashmap_release(tags)
            return HashMap {
                tags: empty_block,
                keys: empty_block,
                values: empty_block,
                length: 0,
                slots: 0,
                gone: 0,
                hash_key: hash_key,
                keys_equal: keys_equal,
                release_key: release_key,
                release_value: release_value,
            }
        }
        let values: *mut U8 = hashmap_alloc_zeroed(slots, sizeof(V))
        if values == empty_block {
            hashmap_release(keys)
            hashmap_release(tags)
            return HashMap {
                tags: empty_block,
                keys: empty_block,
                values: empty_block,
                length: 0,
                slots: 0,
                gone: 0,
                hash_key: hash_key,
                keys_equal: keys_equal,
                release_key: release_key,
                release_value: release_value,
            }
        }
        return HashMap {
            tags: tags,
            keys: keys,
            values: values,
            length: 0,
            slots: slots,
            gone: 0,
            hash_key: hash_key,
            keys_equal: keys_equal,
            release_key: release_key,
            release_value: release_value,
        }
    }

    pub fn len(&self) -> Int {
        return self.length
    }

    pub fn capacity(&self) -> Int {
        return self.slots
    }

    pub fn is_empty(&self) -> Bool {
        return self.length == 0
    }

    /// Tombstones are deletion marks a later insert may reuse.
    pub fn tombstones(&self) -> Int {
        return self.gone
    }

    /// False when `new` could not allocate its blocks. An invalid handle keeps
    /// its hooks and answers every operation without touching memory.
    pub fn is_valid(&self) -> Bool {
        let empty_block: *mut U8 = none
        return self.tags != empty_block
    }

    /// A borrowed pointer to the value stored under `key`, or `none` when the
    /// key is absent. The pointer is only valid until the next `insert` /
    /// `remove` / `free`.
    pub fn get(&self, key: K) -> *mut V {
        let nothing: *mut V = none
        let empty_tag: U8 = 0
        let used_tag: U8 = 1
        if self.slots == 0 {
            return nothing
        }
        let fingerprint: Int = self.hash_key(key)
        var slot: Int = fingerprint
        if slot < 0 {
            slot = 0 - slot
        }
        slot = slot & (self.slots - 1)
        let tag_base: *mut U8 = self.tags
        let key_base: *mut K = self.keys as *mut K
        let value_base: *mut V = self.values as *mut V
        while true {
            let tag_slot: *mut U8 = unsafe {
                tag_base + slot
            }
            let tag: U8 = unsafe {
                *tag_slot
            }
            if tag == empty_tag {
                return nothing
            }
            if tag == used_tag {
                let key_slot: *mut K = unsafe {
                    key_base + slot
                }
                // 存储键按位拷贝进参数位；参数是借用，键与值都不在这里析构。
                let equal: Bool = self.keys_equal(unsafe { *key_slot }, key)
                if equal {
                    let cursor: *mut V = unsafe {
                        value_base + slot
                    }
                    return cursor
                }
            }
            slot = slot + 1 & (self.slots - 1)
        }
    }

    pub fn contains(&self, key: K) -> Bool {
        let empty_tag: U8 = 0
        let used_tag: U8 = 1
        if self.slots == 0 {
            return false
        }
        let fingerprint: Int = self.hash_key(key)
        var slot: Int = fingerprint
        if slot < 0 {
            slot = 0 - slot
        }
        slot = slot & (self.slots - 1)
        let tag_base: *mut U8 = self.tags
        let key_base: *mut K = self.keys as *mut K
        while true {
            let tag_slot: *mut U8 = unsafe {
                tag_base + slot
            }
            let tag: U8 = unsafe {
                *tag_slot
            }
            if tag == empty_tag {
                return false
            }
            if tag == used_tag {
                let key_slot: *mut K = unsafe {
                    key_base + slot
                }
                let equal: Bool = self.keys_equal(unsafe { *key_slot }, key)
                if equal {
                    return true
                }
            }
            slot = slot + 1 & (self.slots - 1)
        }
    }

    /// Inserts `key -> value`, taking ownership of both. Status: 0 new entry,
    /// 1 overwritten entry, -1 invalid handle, -2 growth allocation failed (the
    /// map is unchanged).
    pub fn insert(var self, key: K, value: V) -> Int {
        let empty_tag: U8 = 0
        let used_tag: U8 = 1
        let gone_tag: U8 = 2
        if self.slots == 0 {
            return 0 - 1
        }
        let wanted: Int = self.length + self.gone + 1
        if wanted * 4 > self.slots * 3 {
            if self.slots > 1152921504606846976 {
                return 0 - 2
            }
            let target: Int = self.slots * 2
            let empty_block: *mut U8 = none
            let fresh_tags: *mut U8 = hashmap_alloc_zeroed(target, 1)
            if fresh_tags == empty_block {
                return 0 - 2
            }
            let fresh_keys: *mut U8 = hashmap_alloc_zeroed(target, sizeof(K))
            if fresh_keys == empty_block {
                hashmap_release(fresh_tags)
                return 0 - 2
            }
            let fresh_values: *mut U8 = hashmap_alloc_zeroed(target, sizeof(V))
            if fresh_values == empty_block {
                hashmap_release(fresh_keys)
                hashmap_release(fresh_tags)
                return 0 - 2
            }
            let old_tags: *mut U8 = self.tags
            let old_keys: *mut U8 = self.keys
            let old_values: *mut U8 = self.values
            let old_slots: Int = self.slots
            let mask: Int = target - 1
            let fresh_tag_base: *mut U8 = fresh_tags
            let fresh_key_base: *mut K = fresh_keys as *mut K
            let fresh_value_base: *mut V = fresh_values as *mut V
            let old_tag_base: *mut U8 = old_tags
            let old_key_base: *mut K = old_keys as *mut K
            let old_value_base: *mut V = old_values as *mut V
            var moved: Int = 0
            var index: Int = 0
            while index < old_slots {
                let old_tag_slot: *mut U8 = unsafe {
                    old_tag_base + index
                }
                let old_tag: U8 = unsafe {
                    *old_tag_slot
                }
                if old_tag == used_tag {
                    // 搬迁：旧块里的键值只做位拷贝，析构责任随槽位转给新块，
                    // 旧块本身随后按原始字节释放，不能在这里再析构一次。
                    let old_key_slot: *mut K = unsafe {
                        old_key_base + index
                    }
                    let old_value_slot: *mut V = unsafe {
                        old_value_base + index
                    }
                    let moved_key: K = unsafe {
                        *old_key_slot
                    }
                    let moved_value: V = unsafe {
                        *old_value_slot
                    }
                    let fingerprint: Int = self.hash_key(moved_key)
                    var slot: Int = fingerprint
                    if slot < 0 {
                        slot = 0 - slot
                    }
                    slot = slot & mask
                    while true {
                        let fresh_tag_slot: *mut U8 = unsafe {
                            fresh_tag_base + slot
                        }
                        let fresh_tag: U8 = unsafe {
                            *fresh_tag_slot
                        }
                        if fresh_tag == empty_tag {
                            let fresh_key_slot: *mut K = unsafe {
                                fresh_key_base + slot
                            }
                            let fresh_value_slot: *mut V = unsafe {
                                fresh_value_base + slot
                            }
                            unsafe {
                                *fresh_key_slot = moved_key;
                                *fresh_value_slot = moved_value;
                                *fresh_tag_slot = used_tag;
                            }
                            break
                        }
                        slot = slot + 1 & mask
                    }
                    moved = moved + 1
                }
                index = index + 1
            }
            self.tags = fresh_tags
            self.keys = fresh_keys
            self.values = fresh_values
            self.slots = target
            self.length = moved
            self.gone = 0
            hashmap_release(old_keys)
            hashmap_release(old_values)
            hashmap_release(old_tags)
        }
        let fingerprint: Int = self.hash_key(key)
        var slot: Int = fingerprint
        if slot < 0 {
            slot = 0 - slot
        }
        slot = slot & (self.slots - 1)
        let tag_base: *mut U8 = self.tags
        let key_base: *mut K = self.keys as *mut K
        let value_base: *mut V = self.values as *mut V
        var reusable: Int = 0 - 1
        while true {
            let tag_slot: *mut U8 = unsafe {
                tag_base + slot
            }
            let tag: U8 = unsafe {
                *tag_slot
            }
            if tag == empty_tag {
                var destination: Int = slot
                if reusable >= 0 {
                    destination = reusable
                    self.gone = self.gone - 1
                }
                let target_key_slot: *mut K = unsafe {
                    key_base + destination
                }
                let target_value_slot: *mut V = unsafe {
                    value_base + destination
                }
                let target_tag_slot: *mut U8 = unsafe {
                    tag_base + destination
                }
                unsafe {
                    *target_key_slot = key;
                    *target_value_slot = value;
                    *target_tag_slot = used_tag;
                }
                self.length = self.length + 1
                return 0
            }
            if tag == gone_tag {
                if reusable < 0 {
                    reusable = slot
                }
            } else {
                let key_slot: *mut K = unsafe {
                    key_base + slot
                }
                let equal: Bool = self.keys_equal(unsafe { *key_slot }, key)
                if equal {
                    // 覆盖写：旧键旧值交给释放钩子，新键新值接管槽位。
                    let old_key_slot: *mut K = unsafe {
                        key_base + slot
                    }
                    let old_value_slot: *mut V = unsafe {
                        value_base + slot
                    }
                    let old_key_status: Int = self.release_key(unsafe { *old_key_slot })
                    let old_value_status: Int = self.release_value(unsafe { *old_value_slot })
                    unsafe {
                        *old_key_slot = key;
                        *old_value_slot = value;
                    }
                    return 1
                }
            }
            slot = slot + 1 & (self.slots - 1)
        }
    }

    /// Removes `key` when present: the stored key is dropped and the value's
    /// ownership is returned as `Option.V`.
    pub fn remove(var self, key: K) -> Option[V] {
        let empty_tag: U8 = 0
        let used_tag: U8 = 1
        let gone_tag: U8 = 2
        if self.slots == 0 {
            return Option.None
        }
        let fingerprint: Int = self.hash_key(key)
        var slot: Int = fingerprint
        if slot < 0 {
            slot = 0 - slot
        }
        slot = slot & (self.slots - 1)
        let tag_base: *mut U8 = self.tags
        let key_base: *mut K = self.keys as *mut K
        let value_base: *mut V = self.values as *mut V
        while true {
            let tag_slot: *mut U8 = unsafe {
                tag_base + slot
            }
            let tag: U8 = unsafe {
                *tag_slot
            }
            if tag == empty_tag {
                return Option.None
            }
            if tag == used_tag {
                let key_slot: *mut K = unsafe {
                    key_base + slot
                }
                let equal: Bool = self.keys_equal(unsafe { *key_slot }, key)
                if equal {
                    let value_slot: *mut V = unsafe {
                        value_base + slot
                    }
                    let taken: V = unsafe {
                        *value_slot
                    }
                    // 键的所有权留在表里：删除即交给释放钩子，槽位变成墓碑；
                    // 值按位搬进返回值，所有权转回调用方。
                    let released_key: Int = self.release_key(unsafe { *key_slot })
                    unsafe {
                        *tag_slot = gone_tag;
                    }
                    self.length = self.length - 1
                    self.gone = self.gone + 1
                    return Option.Some(taken)
                }
            }
            slot = slot + 1 & (self.slots - 1)
        }
    }

    /// Drops every live entry and empties the table without releasing it.
    pub fn clear(var self) -> Int {
        let empty_block: *mut U8 = none
        let empty_tag: U8 = 0
        let used_tag: U8 = 1
        if self.tags == empty_block {
            return 1
        }
        let tag_base: *mut U8 = self.tags
        let key_base: *mut K = self.keys as *mut K
        let value_base: *mut V = self.values as *mut V
        var index: Int = 0
        while index < self.slots {
            let tag_slot: *mut U8 = unsafe {
                tag_base + index
            }
            let tag: U8 = unsafe {
                *tag_slot
            }
            if tag == used_tag {
                // 键与值逐槽交给释放钩子；钩子负责释放各自的资源。
                let key_slot: *mut K = unsafe {
                    key_base + index
                }
                let value_slot: *mut V = unsafe {
                    value_base + index
                }
                let released_key: Int = self.release_key(unsafe { *key_slot })
                let released_value: Int = self.release_value(unsafe { *value_slot })
                unsafe {
                    *tag_slot = empty_tag;
                }
            }
            index = index + 1
        }
        self.length = 0
        self.gone = 0
        return 0
    }

    /// Slot tag for iteration: 1 used, 2 gone, 0 empty, -1 out of range.
    pub fn slot_tag(&self, index: Int) -> Int {
        let empty_tag: U8 = 0
        let used_tag: U8 = 1
        let gone_tag: U8 = 2
        if self.slots == 0 {
            return 0 - 1
        }
        if index < 0 {
            return 0 - 1
        }
        if index >= self.slots {
            return 0 - 1
        }
        let tag_base: *mut U8 = self.tags
        let tag_slot: *mut U8 = unsafe {
            tag_base + index
        }
        let tag: U8 = unsafe {
            *tag_slot
        }
        if tag == used_tag {
            return 1
        }
        if tag == gone_tag {
            return 2
        }
        return 0
    }

    /// Borrowed pointer to the key in slot `index`, or `none` when the index is
    /// out of range. Read it only when `slot_tag(index)` is 1.
    pub fn slot_key_pointer(&self, index: Int) -> *mut K {
        let nothing: *mut K = none
        if self.slots == 0 {
            return nothing
        }
        if index < 0 {
            return nothing
        }
        if index >= self.slots {
            return nothing
        }
        let key_base: *mut K = self.keys as *mut K
        let cursor: *mut K = unsafe {
            key_base + index
        }
        return cursor
    }

    /// Borrowed pointer to the value in slot `index`, or `none` when the index
    /// is out of range. Read it only when `slot_tag(index)` is 1.
    pub fn slot_value_pointer(&self, index: Int) -> *mut V {
        let nothing: *mut V = none
        if self.slots == 0 {
            return nothing
        }
        if index < 0 {
            return nothing
        }
        if index >= self.slots {
            return nothing
        }
        let value_base: *mut V = self.values as *mut V
        let cursor: *mut V = unsafe {
            value_base + index
        }
        return cursor
    }

    /// Drops every live key and value and releases the three blocks. Status:
    /// 0 released, 1 already invalid.
    pub fn free(move self) -> Int {
        let empty_tag: U8 = 0
        let used_tag: U8 = 1
        let empty_block: *mut U8 = none
        if self.tags == empty_block {
            return 1
        }
        let tag_base: *mut U8 = self.tags
        let key_base: *mut K = self.keys as *mut K
        let value_base: *mut V = self.values as *mut V
        var index: Int = 0
        while index < self.slots {
            let tag_slot: *mut U8 = unsafe {
                tag_base + index
            }
            let tag: U8 = unsafe {
                *tag_slot
            }
            if tag == used_tag {
                // 键与值逐槽交给释放钩子，随后整块释放原始内存。
                let key_slot: *mut K = unsafe {
                    key_base + index
                }
                let value_slot: *mut V = unsafe {
                    value_base + index
                }
                let released_key: Int = self.release_key(unsafe { *key_slot })
                let released_value: Int = self.release_value(unsafe { *value_slot })
            }
            index = index + 1
        }
        let tags_block: *mut U8 = self.tags
        let keys_block: *mut U8 = self.keys
        let values_block: *mut U8 = self.values
        hashmap_release(keys_block)
        hashmap_release(values_block)
        hashmap_release(tags_block)
        return 0
    }
}
