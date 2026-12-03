package std.hashmap

use std.option.Option as Option
use std.result.Result as Result

/// Why a map operation could not be carried out. `Grow` is the only
/// recoverable failure a map has: the bucket arrays could not be reallocated
/// (or the map handed in has no state block at all). A structurally corrupt
/// map is a program bug rather than a failure a caller can handle, so it has
/// no variant of its own. There is deliberately no `Error` type name: two
/// packages each exporting `Error` collide in the dependency bridge.
pub enum MapError {
    Grow,
}

/// Local shims over `std.option`'s generics: a generic stdlib function
/// cannot be handed a call result directly, so the two private helpers below
/// take an already-bound `Option[Int]`. They stay private, so the public
/// surface is still `Result`/`Option` only.
fn option_present(value: Option[Int]) -> Bool {
    return match value {
        Option.Some(inner) => true,
        Option.None => false,
    }
}

fn option_inner(value: Option[Int]) -> Int {
    return match value {
        Option.Some(inner) => inner,
        Option.None => 0,
    }
}

// An associative container over raw heap blocks: open addressing (linear probing)
// with `Int` keys and `Int` values.
//
// This package is deliberately **concrete** rather than generic. Three measured
// limits drove that decision:
//
// 1. A generic function body is forwarded into the consuming package by
//    substituting type parameters in its source text, and that bridge does not
//    carry the concrete helpers the body calls. A consumer of `vec_new`-shaped
//    generic code must import the package's internal allocator itself before the
//    forwarding works. A concrete map is called normally, with nothing extra to
//    import.
// 2. A generic struct handed back over a package boundary is fine, but growing
//    one by value would strand the caller's copy.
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
// Not shipped, and why: a `String`-keyed map needs either ownership of copied
// key bytes or a lifetime contract this language cannot express. The package
// exports `hash_string` so a caller can hash a `String` today, and a later
// revision can add `MapStrInt` once key ownership lands.

extern "c" {
    fn calloc(count: Int, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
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

fn bytes_alloc_zeroed(count: Int, bytes: Int) -> *mut U8 {
    return unsafe {
        calloc(count, bytes)
    }
}

fn bytes_release(block: *mut U8) -> Int {
    unsafe {
        free(block);
    }
    return 0
}

fn int_size(witness: *mut Int) -> Int {
    let next: *mut Int = unsafe {
        witness + 1
    }
    let next_bytes: Int = unsafe {
        next as Int
    }
    let base_bytes: Int = unsafe {
        witness as Int
    }
    return next_bytes - base_bytes
}

fn tag_size(witness: *mut U8) -> Int {
    let next: *mut U8 = unsafe {
        witness + 1
    }
    let next_bytes: Int = unsafe {
        next as Int
    }
    let base_bytes: Int = unsafe {
        witness as Int
    }
    return next_bytes - base_bytes
}

fn state_size(witness: *mut MapState) -> Int {
    let next: *mut MapState = unsafe {
        witness + 1
    }
    let next_bytes: Int = unsafe {
        next as Int
    }
    let base_bytes: Int = unsafe {
        witness as Int
    }
    return next_bytes - base_bytes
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

fn string_address(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    return unsafe {
        *view
    }
}

fn string_length(text: String) -> Int {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    let length_slot: *const Int = unsafe {
        view as *const Int
    }
    let second: *const Int = unsafe {
        length_slot + 1
    }
    return unsafe {
        *second
    }
}

fn string_byte_at(text: String, index: Int) -> Int {
    let base: *const U8 = string_address(text)
    let cursor: *const U8 = unsafe {
        base + index
    }
    let loaded: U8 = unsafe {
        *cursor
    }
    return loaded as Int
}

/// FNV-1a over the string's bytes, folded through the same mix as `hash_int`
/// so either kind of key lands under one bucket rule.
pub fn hash_string(text: String) -> Int {
    let width: Int = string_length(text)
    var accumulator: Int = 0x1b3
    var index: Int = 0
    while index < width {
        let byte: Int = string_byte_at(text, index)
        accumulator = accumulator ^ byte
        accumulator = accumulator * MIX_1
        index = index + 1
    }
    return hash_int(accumulator)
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

fn state_read(state: *mut MapState) -> MapState {
    return unsafe {
        *state
    }
}

fn state_write(state: *mut MapState, replacement: MapState) -> Int {
    unsafe {
        *state = replacement;
    }
    return 0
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
    let witness: *mut MapState = none
    let state_raw: *mut U8 = bytes_alloc_zeroed(1, state_size(witness))
    if state_raw == none {
        return MapIntInt { state: nothing }
    }
    let keys_raw: *mut U8 = bytes_alloc_zeroed(wanted, int_size(none))
    if keys_raw == none {
        let dropped_state: Int = bytes_release(state_raw)
        return MapIntInt { state: nothing }
    }
    let values_raw: *mut U8 = bytes_alloc_zeroed(wanted, int_size(none))
    if values_raw == none {
        let dropped_keys: Int = bytes_release(keys_raw)
        let dropped_state: Int = bytes_release(state_raw)
        return MapIntInt { state: nothing }
    }
    let tags_raw: *mut U8 = bytes_alloc_zeroed(wanted, tag_size(none))
    if tags_raw == none {
        let dropped_values: Int = bytes_release(values_raw)
        let dropped_keys: Int = bytes_release(keys_raw)
        let dropped_state: Int = bytes_release(state_raw)
        return MapIntInt { state: nothing }
    }
    let keys: *mut Int = keys_raw as *mut Int
    let values: *mut Int = values_raw as *mut Int
    let tags: *mut U8 = tags_raw
    let state: *mut MapState = state_raw as *mut MapState
    let written: Int = state_write(state, MapState { capacity: wanted, len: 0, tombstones: 0, keys: keys, values: values, tags: tags })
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
    return state_read(map.state).len
}

pub fn map_capacity(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    return state_read(map.state).capacity
}

pub fn map_is_empty(map: MapIntInt) -> Bool {
    return map_len(map) == 0
}

pub fn map_tombstones(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    return state_read(map.state).tombstones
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
    let state: MapState = state_read(map.state)
    let old_capacity: Int = state.capacity
    let old_keys: *mut Int = state.keys
    let old_values: *mut Int = state.values
    let old_tags: *mut U8 = state.tags
    let wanted: Int = old_capacity * 2
    let fresh_keys_raw: *mut U8 = bytes_alloc_zeroed(wanted, int_size(none))
    if fresh_keys_raw == none {
        return 1
    }
    let fresh_keys: *mut Int = fresh_keys_raw as *mut Int
    let fresh_values_raw: *mut U8 = bytes_alloc_zeroed(wanted, int_size(none))
    if fresh_values_raw == none {
        let dropped: Int = bytes_release(fresh_keys_raw)
        return 1
    }
    let fresh_values: *mut Int = fresh_values_raw as *mut Int
    let fresh_tags: *mut U8 = bytes_alloc_zeroed(wanted, tag_size(none))
    if fresh_tags == none {
        let dropped_keys: Int = bytes_release(fresh_keys_raw)
        let dropped_values: Int = bytes_release(fresh_values_raw)
        return 1
    }
    let fresh: MapState = MapState { capacity: wanted, len: state.len, tombstones: 0, keys: fresh_keys, values: fresh_values, tags: fresh_tags }
    let installed: Int = state_write(map.state, fresh)
    let rehashed: Int = reinsert(fresh, old_keys, old_values, old_tags, old_capacity)
    let dropped_old_keys: Int = bytes_release(old_keys as *mut U8)
    let dropped_old_values: Int = bytes_release(old_values as *mut U8)
    let dropped_old_tags: Int = bytes_release(old_tags)
    return 0
}

// --- public map operations ------------------------------------------------

/// `Ok(true)` when the key was new, `Ok(false)` when an existing entry was
/// overwritten, `Err(MapError.Grow)` when the map could not grow.
pub fn map_insert(map: MapIntInt, key: Int, value: Int) -> Result[Bool, MapError] {
    if !map_valid(map) {
        return Result.Err(MapError.Grow)
    }
    let state: MapState = state_read(map.state)
    // Grow once live entries plus tombstones reach 3/4 of the buckets, so a
    // probe run can never fill the block.
    let occupied: Int = state.len + state.tombstones
    if (occupied + 1) * 4 >= state.capacity * 3 {
        let grown: Int = grow(map)
        if grown != 0 {
            return Result.Err(MapError.Grow)
        }
    }
    let current: MapState = state_read(map.state)
    let found: Option[Int] = probe_for_insert(current, key)
    if !option_present(found) {
        return Result.Err(MapError.Grow)
    }
    let slot: Int = option_inner(found)
    let tag: U8 = tag_at(current, slot)
    let written: Int = write_slot(current, slot, key, value, TAG_USED)
    if tag == TAG_USED {
        return Result.Ok(false)
    }
    let replaced: MapState = MapState { capacity: current.capacity, len: current.len + 1, tombstones: current.tombstones, keys: current.keys, values: current.values, tags: current.tags }
    if tag == TAG_GONE {
        let reused: MapState = MapState { capacity: current.capacity, len: current.len + 1, tombstones: current.tombstones - 1, keys: current.keys, values: current.values, tags: current.tags }
        let stored: Int = state_write(map.state, reused)
        return Result.Ok(true)
    }
    let stored: Int = state_write(map.state, replaced)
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
    let state: MapState = state_read(map.state)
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
    let state: MapState = state_read(map.state)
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
    let state: MapState = state_read(map.state)
    let found: Option[Int] = find_slot(state, key)
    if !option_present(found) {
        return false
    }
    let slot: Int = option_inner(found)
    let buried: Int = write_slot(state, slot, 0, 0, TAG_GONE)
    let replacement: MapState = MapState { capacity: state.capacity, len: state.len - 1, tombstones: state.tombstones + 1, keys: state.keys, values: state.values, tags: state.tags }
    let stored: Int = state_write(map.state, replacement)
    return true
}

// --- inspection -----------------------------------------------------------
// Iteration is "walk `0 .. map_capacity(map)` and keep the slots whose
// `map_slot_used` holds". This is also what lets a test observe collisions.

pub fn map_slot_used(map: MapIntInt, slot: Int) -> Bool {
    if !map_valid(map) {
        return false
    }
    let state: MapState = state_read(map.state)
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
    return Option.Some(key_at(state_read(map.state), slot))
}

pub fn map_slot_value(map: MapIntInt, slot: Int) -> Option[Int] {
    if !map_slot_used(map, slot) {
        return Option.None
    }
    return Option.Some(value_at(state_read(map.state), slot))
}

/// Counts the occupied slots; a consistent map reports the same number as
/// `map_len`.
pub fn map_occupied(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    let state: MapState = state_read(map.state)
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

/// Releases every block the map owns, and reports the sum of the release
/// statuses (`0` for a null map, which owns nothing).
fn release_state(map: MapIntInt) -> Int {
    if !map_valid(map) {
        return 0
    }
    let state: MapState = state_read(map.state)
    let keys: *mut Int = state.keys
    let values: *mut Int = state.values
    let tags: *mut U8 = state.tags
    let raw: *mut MapState = map.state
    let dropped_keys: Int = bytes_release(keys as *mut U8)
    let dropped_values: Int = bytes_release(values as *mut U8)
    let dropped_tags: Int = bytes_release(tags)
    let dropped_state: Int = bytes_release(raw as *mut U8)
    return dropped_keys + dropped_values + dropped_tags + dropped_state
}

impl MapIntInt {
    /// Releases the map. `move self` is what makes this safe to call exactly
    /// once: the binding is consumed, so a second `free` on the same binding
    /// is a compile error ("used after move") rather than a double `free` of
    /// the same four blocks.
    pub fn free(move self) -> Int {
        return release_state(self)
    }
}
