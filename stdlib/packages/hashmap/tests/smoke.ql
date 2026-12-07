use std.hashmap.HashMap as HashMap
use std.hashmap.hash_int as hash_int
use std.hashmap.hashmap_release as hashmap_release
use std.hashmap.string_equals as string_equals
use std.hashmap.hash_string as hash_string
use std.hashmap.map_capacity as map_capacity
use std.hashmap.map_contains as map_contains
use std.hashmap.map_get as map_get
use std.hashmap.map_insert as map_insert
use std.hashmap.map_is_empty as map_is_empty
use std.hashmap.map_len as map_len
use std.hashmap.map_new as map_new
use std.hashmap.map_occupied as map_occupied
use std.hashmap.map_remove as map_remove
use std.hashmap.map_slot_key as map_slot_key
use std.hashmap.map_slot_used as map_slot_used
use std.hashmap.map_slot_value as map_slot_value
use std.hashmap.map_tombstones as map_tombstones
use std.hashmap.MapError as MapError
use std.hashmap.MapIntInt as MapIntInt
use std.hashmap.MapStrInt as MapStrInt
use std.option.Option as Option
use std.result.Result as Result
use std.string.String.{cell, concat, set_byte}

// Assertions return 0 on success; `check_*` returns 1 on failure so a test can
// sum them and report the first failure code.
fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_insert(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// 公共码表断言：`MapError.code()` 的数值是对外承诺的一部分（退出码/日志），
/// 钉在字面值上，改数值必须同时改这里和错误契约文档。
fn code_status() -> Int {
    // 变体构造表达式不能直接当方法接收者（LLVM 后端限制），先绑到局部变量。
    let grow = MapError.Grow
    return check_int(grow.code(), 1)
}

/// `map_insert` answers `Result[Bool, MapError]`: `Ok(true)` a new key,
/// `Ok(false)` an overwritten one, `Err(MapError.Grow)` a map that could not
/// grow. This keeps the old three numbers so a case reads the same.
fn insert_code(result: Result[Bool, MapError]) -> Int {
    return match result {
        Result.Ok(was_new) => new_or_replaced(was_new),
        Result.Err(reason) => 2,
    }
}

fn new_or_replaced(was_new: Bool) -> Int {
    if was_new {
        return 0
    }
    return 1
}

/// `map_remove` answers `Bool`; the old code was `0` removed / `1` absent.
fn remove_code(removed: Bool) -> Int {
    if removed {
        return 0
    }
    return 1
}

/// `map_get` answers `Option[Int]`. A case that asserts "absent" passes the
/// value it used to pass as the fallback, and "present" passes a value the
/// map cannot hold.
fn get_value(actual: Option[Int], fallback: Int) -> Int {
    return match actual {
        Option.Some(inner) => inner,
        Option.None => fallback,
    }
}

/// Hashes must be deterministic, and distinct across a small key set.
fn hash_status() -> Int {
    let first: Int = hash_int(1)
    let again: Int = hash_int(1)
    let other: Int = hash_int(2)
    let negatives: Int = hash_int(0 - 1)
    let zero: Int = hash_int(0)
    let status = check_int(first, again) + check_bool(first != other, true) + check_bool(negatives != zero, true)
    let width: Int = hash_string("hello")
    let width_again: Int = hash_string("hello")
    let different: Int = hash_string("world")
    return status + check_int(width, width_again) + check_bool(width != different, true)
}

/// A fresh map: eight buckets, empty, absent keys read as the fallback.
fn new_status() -> Int {
    let map: MapIntInt = map_new(4)
    let status = check_int(map_capacity(map), 8) + check_int(map_len(map), 0) + check_bool(map_is_empty(map), true)
    let absent: Int = get_value(map_get(map, 7), 0 - 1)
    let missing: Int = get_value(map_get(map, 7), 0)
    let present: Bool = map_contains(map, 7)
    let freed: Int = map.free()
    return status + check_int(absent, 0 - 1) + check_int(missing, 0) + check_bool(present, false) + check_int(freed, 0)
}

/// One insert, then a read, then an overwrite that keeps the length at one.
fn insert_status() -> Int {
    let map: MapIntInt = map_new(8)
    let first: Int = insert_code(map_insert(map, 42, 100))
    let read_back: Int = get_value(map_get(map, 42), 0 - 1)
    let present: Bool = map_contains(map, 42)
    let status = check_insert(first, 0) + check_int(read_back, 100) + check_bool(present, true) + check_int(map_len(map), 1)
    let again: Int = insert_code(map_insert(map, 42, 200))
    let replaced: Int = get_value(map_get(map, 42), 0 - 1)
    let other_missing: Int = get_value(map_get(map, 41), 0 - 2)
    let freed: Int = map.free()
    return status + check_insert(again, 1) + check_int(replaced, 200) + check_int(other_missing, 0 - 2) + check_int(freed, 0)
}

/// Capacity is a power of two of at least eight whatever the caller asked for.
fn capacity_status() -> Int {
    let tiny: MapIntInt = map_new(0)
    let negative: MapIntInt = map_new(0 - 3)
    let odd: MapIntInt = map_new(5)
    let exact: MapIntInt = map_new(16)
    let status = check_int(map_capacity(tiny), 8) + check_int(map_capacity(negative), 8) + check_int(map_capacity(odd), 8) + check_int(map_capacity(exact), 16)
    let first: Int = tiny.free()
    let second: Int = negative.free()
    let third: Int = odd.free()
    let fourth: Int = exact.free()
    return status + first + second + third + fourth
}

/// Collisions: keys that share `hash_int(key) & 7` must all be reachable.
/// This is the case open addressing exists for, so it is asserted explicitly.
fn collision_status() -> Int {
    // With an eight bucket table, `bucket_of` is `hash & 7`. Collect the first
    // five keys landing in bucket 0 so the walk crosses real collisions.
    var found: Int = 0
    var first: Int = 0
    var second: Int = 0
    var third: Int = 0
    var fourth: Int = 0
    var fifth: Int = 0
    var candidate: Int = 0
    while found < 5 {
        let bucket: Int = hash_int(candidate) & 7
        if bucket == 0 {
            if found == 0 {
                first = candidate
            } else {
                if found == 1 {
                    second = candidate
                } else {
                    if found == 2 {
                        third = candidate
                    } else {
                        if found == 3 {
                            fourth = candidate
                        } else {
                            fifth = candidate
                        }
                    }
                }
            }
            found = found + 1
        }
        candidate = candidate + 1
    }
    let map: MapIntInt = map_new(8)
    let s1: Int = insert_code(map_insert(map, first, 10))
    let s2: Int = insert_code(map_insert(map, second, 20))
    let s3: Int = insert_code(map_insert(map, third, 30))
    let s4: Int = insert_code(map_insert(map, fourth, 40))
    let s5: Int = insert_code(map_insert(map, fifth, 50))
    let status = check_int(map_len(map), 5) + check_int(s1 + s2 + s3 + s4 + s5, 0)
    let reads = check_int(get_value(map_get(map, first), 0 - 1), 10) + check_int(get_value(map_get(map, second), 0 - 1), 20) + check_int(get_value(map_get(map, third), 0 - 1), 30) + check_int(get_value(map_get(map, fourth), 0 - 1), 40) + check_int(get_value(map_get(map, fifth), 0 - 1), 50)
    let occupied: Int = map_occupied(map)
    let freed: Int = map.free()
    return status + reads + check_int(occupied, 5) + check_int(freed, 0)
}

/// Growth: a hundred sequential inserts all survive the doubling, and the
/// capacity really grew past the initial eight.
fn growth_status() -> Int {
    var map: MapIntInt = map_new(8)
    var index: Int = 0
    var insert_status_total: Int = 0
    while index < 100 {
        insert_status_total = insert_status_total + insert_code(map_insert(map, index, index * 3))
        index = index + 1
    }
    let status = check_int(map_len(map), 100) + check_int(insert_status_total, 0) + check_bool(map_capacity(map) > 8, true)
    var read_status: Int = 0
    index = 0
    while index < 100 {
        read_status = read_status + check_int(get_value(map_get(map, index), 0 - 1), index * 3)
        index = index + 1
    }
    let occupied: Int = map_occupied(map)
    let freed: Int = map.free()
    return status + read_status + check_int(occupied, 100) + check_int(freed, 0)
}

/// Deletion leaves a tombstone, a later insert reuses it, and lookups past a
/// tombstone still find their key.
fn removal_status() -> Int {
    // Three keys in the same bucket, so removing the middle one leaves a
    // tombstone between two live entries of one probe run.
    var found: Int = 0
    var first: Int = 0
    var second: Int = 0
    var third: Int = 0
    var candidate: Int = 0
    while found < 3 {
        let bucket: Int = hash_int(candidate) & 7
        if bucket == 5 {
            if found == 0 {
                first = candidate
            } else {
                if found == 1 {
                    second = candidate
                } else {
                    third = candidate
                }
            }
            found = found + 1
        }
        candidate = candidate + 1
    }
    let map: MapIntInt = map_new(8)
    let s1: Int = insert_code(map_insert(map, first, 1))
    let s2: Int = insert_code(map_insert(map, second, 2))
    let s3: Int = insert_code(map_insert(map, third, 3))
    let removed: Int = remove_code(map_remove(map, second))
    let after_status = check_int(map_len(map), 2) + check_int(map_tombstones(map), 1) + check_bool(map_contains(map, second), false)
    // Both neighbours of the tombstone must still be reachable.
    let neighbours = check_int(get_value(map_get(map, first), 0 - 1), 1) + check_int(get_value(map_get(map, third), 0 - 1), 3)
    let absent_removal: Int = remove_code(map_remove(map, second))
    let absent_status = check_int(absent_removal, 1)
    // Reusing the tombstone: the same key comes back and the tombstone count
    // returns to zero.
    let reinstated: Int = insert_code(map_insert(map, second, 22))
    let reused_status = check_int(reinstated, 0) + check_int(map_tombstones(map), 0) + check_int(get_value(map_get(map, second), 0 - 1), 22) + check_int(map_len(map), 3)
    let freed: Int = map.free()
    return s1 + s2 + s3 + check_int(removed, 0) + after_status + neighbours + absent_status + reused_status + check_int(freed, 0)
}

/// Iteration over the slots visits exactly the live entries.
fn iteration_status() -> Int {
    let map: MapIntInt = map_new(8)
    let status = check_int(insert_code(map_insert(map, 11, 110)), 0) + check_int(insert_code(map_insert(map, 22, 220)), 0) + check_int(insert_code(map_insert(map, 33, 330)), 0)
    let capacity: Int = map_capacity(map)
    var seen: Int = 0
    var summed_keys: Int = 0
    var summed_values: Int = 0
    var slot: Int = 0
    while slot < capacity {
        let used: Bool = map_slot_used(map, slot)
        if used {
            seen = seen + 1
            summed_keys = summed_keys + get_value(map_slot_key(map, slot), 0)
            summed_values = summed_values + get_value(map_slot_value(map, slot), 0)
        }
        slot = slot + 1
    }
    let out_of_range = check_bool(map_slot_used(map, capacity), false) + check_bool(map_slot_used(map, 0 - 1), false) + check_int(get_value(map_slot_key(map, capacity), 0 - 9), 0 - 9) + check_int(get_value(map_slot_value(map, 0 - 1), 0 - 9), 0 - 9)
    let freed: Int = map.free()
    return status + check_int(seen, 3) + check_int(summed_keys, 66) + check_int(summed_values, 660) + out_of_range + check_int(freed, 0)
}

/// Clear by removing everything: length returns to zero and every key is gone.
fn clear_status() -> Int {
    let map: MapIntInt = map_new(8)
    var index: Int = 0
    var inserted: Int = 0
    while index < 12 {
        inserted = inserted + insert_code(map_insert(map, index, index))
        index = index + 1
    }
    index = 0
    var removed: Int = 0
    while index < 12 {
        removed = removed + remove_code(map_remove(map, index))
        index = index + 1
    }
    let status = check_int(inserted, 0) + check_int(removed, 0) + check_int(map_len(map), 0) + check_bool(map_is_empty(map), true) + check_int(map_occupied(map), 0)
    let freed: Int = map.free()
    return status + check_int(freed, 0)
}

/// Adversarial clustering: forty keys forced into the same bucket of the initial
/// table, so the probe walk — not key spread — is what has to stay correct.
fn clustering_status() -> Int {
    let map: MapIntInt = map_new(8)
    var found: Int = 0
    var candidate: Int = 0
    var inserted: Int = 0
    while found < 40 {
        let bucket: Int = hash_int(candidate) & 7
        if bucket == 3 {
            inserted = inserted + insert_code(map_insert(map, candidate, candidate))
            found = found + 1
        }
        candidate = candidate + 1
    }
    let status = check_int(inserted, 0) + check_int(map_len(map), 40) + check_bool(map_capacity(map) >= 64, true)
    found = 0
    candidate = 0
    var read_status: Int = 0
    while found < 40 {
        let bucket: Int = hash_int(candidate) & 7
        if bucket == 3 {
            read_status = read_status + check_int(get_value(map_get(map, candidate), 0 - 1), candidate)
            found = found + 1
        }
        candidate = candidate + 1
    }
    // Remove the first twenty: they leave tombstones inside one probe run.
    found = 0
    candidate = 0
    var removed_status: Int = 0
    while found < 20 {
        let bucket: Int = hash_int(candidate) & 7
        if bucket == 3 {
            removed_status = removed_status + check_int(remove_code(map_remove(map, candidate)), 0)
            found = found + 1
        }
        candidate = candidate + 1
    }
    let after = check_int(map_tombstones(map), 20) + check_int(map_len(map), 20) + check_int(map_occupied(map), 20)
    // Re-insert all forty: survivors overwrite, removed keys reuse tombstones.
    found = 0
    candidate = 0
    var rewrote: Int = 0
    var revived: Int = 0
    while found < 40 {
        let bucket: Int = hash_int(candidate) & 7
        if bucket == 3 {
            let outcome: Int = insert_code(map_insert(map, candidate, candidate + 2))
            if outcome == 1 {
                rewrote = rewrote + 1
            }
            if outcome == 0 {
                revived = revived + 1
            }
            found = found + 1
        }
        candidate = candidate + 1
    }
    let reuse_status = check_int(rewrote, 20) + check_int(revived, 20) + check_int(map_tombstones(map), 0) + check_int(map_len(map), 40)
    found = 0
    candidate = 0
    var final_status: Int = 0
    while found < 40 {
        let bucket: Int = hash_int(candidate) & 7
        if bucket == 3 {
            final_status = final_status + check_int(get_value(map_get(map, candidate), 0 - 1), candidate + 2)
            found = found + 1
        }
        candidate = candidate + 1
    }
    let freed: Int = map.free()
    return status + read_status + removed_status + after + reuse_status + final_status + check_int(freed, 0)
}

/// Defect: `map_new` used to ignore a failed allocation (a null bucket array
/// with a live state pointer, so the next insert faulted) and `slot_count`
/// used to hang on a capacity above `2^62` (the rounding loop overflowed and
/// never terminated). A capacity too large to represent is now a null map that
/// answers like an empty one, and insert reports `2` instead of faulting.
fn hostile_capacity_status() -> Int {
    let absurd: MapIntInt = map_new(1152921504606846977)
    let status = check_int(map_capacity(absurd), 0) + check_int(map_len(absurd), 0) + check_bool(map_is_empty(absurd), true)
    let refused: Int = insert_code(map_insert(absurd, 1, 10))
    let freed: Int = absurd.free()
    return status + check_int(refused, 2) + check_int(freed, 0)
}

/// Defect: `map_free` took the map by value, so freeing twice in a row
/// corrupted the heap and freeing left the caller's binding dangling. It is a
/// `move self` method now: the double free below is a compile error, so the
/// test that can be written is "one free consumes the binding and reports 0".
fn free_once_status() -> Int {
    let map: MapIntInt = map_new(8)
    let planted: Int = insert_code(map_insert(map, 5, 50))
    let read: Int = get_value(map_get(map, 5), 0 - 1)
    let freed: Int = map.free()
    return check_int(planted, 0) + check_int(read, 50) + check_int(freed, 0)
}

/// Defect: `map_new` allocated the three bucket arrays and never looked at the
/// results, so an allocation that could not succeed left `state != none` with
/// three null arrays and the next `insert` wrote through a null pointer
/// (`0xC0000005`). `2^40` buckets is 8 TiB of keys plus 8 TiB of values
/// plus 1 TiB of tags, so `calloc` refuses and the whole map must be refused
/// with it — every block that did succeed released on the way out.
fn allocation_failure_status() -> Int {
    let huge: MapIntInt = map_new(1099511627776)
    let status = check_int(map_capacity(huge), 0) + check_int(map_len(huge), 0) + check_bool(map_is_empty(huge), true)
    let refused: Int = insert_code(map_insert(huge, 5, 50))
    let absent: Int = get_value(map_get(huge, 5), 0 - 1)
    let freed: Int = huge.free()
    return status + check_int(refused, 2) + check_int(absent, 0 - 1) + check_int(freed, 0)
}

// --- `MapStrInt`: string keys --------------------------------------------
// A string-keyed map copies each key's bytes into an arena it owns, so these
// cases also check the ownership contract: mutating the caller's buffer after
// `insert` must not change what the map stores.

/// A fresh string map answers like an empty one and refuses nothing that an
/// empty map should refuse.
fn str_new_status() -> Int {
    let map: MapStrInt = MapStrInt.new(4)
    let status = check_int(map.len(), 0) + check_bool(map.is_empty(), true)
    let absent: Int = get_value(map.get("alpha"), 0 - 1)
    let removed: Bool = map.remove("alpha")
    let freed: Int = map.free()
    return status + check_int(absent, 0 - 1) + check_bool(removed, false) + check_int(freed, 0)
}

/// Insert, read, overwrite, absent key, and the empty string as a valid key.
fn str_insert_status() -> Int {
    let map: MapStrInt = MapStrInt.new(8)
    let first: Int = insert_code(map.insert("alpha", 1))
    let read: Int = get_value(map.get("alpha"), 0 - 1)
    let len: Int = map.len()
    let again: Int = insert_code(map.insert("alpha", 2))
    let replaced: Int = get_value(map.get("alpha"), 0 - 1)
    let other: Int = get_value(map.get("beta"), 0 - 2)
    let empty_key: Int = insert_code(map.insert("", 9))
    let empty_read: Int = get_value(map.get(""), 0 - 3)
    let keys: Int = map.len()
    let freed: Int = map.free()
    return check_int(first, 0) + check_int(read, 1) + check_int(len, 1) + check_int(again, 1) + check_int(replaced, 2) + check_int(other, 0 - 2) + check_int(empty_key, 0) + check_int(empty_read, 9) + check_int(keys, 2) + check_int(freed, 0)
}

/// 64 distinct generated keys: grows the bucket arrays (8 -> 128) and the key
/// arena (0 -> 256 bytes), then reads every key back. Collisions are covered
/// here rather than asserted: 64 keys cannot fit in 8 buckets without sharing
/// probe runs, so every read that finds its key exercised byte comparison.
fn str_growth_status() -> Int {
    let map: MapStrInt = MapStrInt.new(8)
    let prefixes: [String; 8] = ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7"]
    let suffixes: [String; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"]
    var status: Int = 0
    var left: Int = 0
    while left < 8 {
        var right: Int = 0
        while right < 8 {
            let key: String = concat(prefixes[left], suffixes[right])
            status = status + insert_code(map.insert(key, left * 8 + right))
            right = right + 1
        }
        left = left + 1
    }
    status = status + check_int(map.len(), 64)
    var verify_left: Int = 0
    while verify_left < 8 {
        var verify_right: Int = 0
        while verify_right < 8 {
            let key: String = concat(prefixes[verify_left], suffixes[verify_right])
            status = status + check_int(get_value(map.get(key), 0 - 1), verify_left * 8 + verify_right)
            verify_right = verify_right + 1
        }
        verify_left = verify_left + 1
    }
    let freed: Int = map.free()
    return status + check_int(freed, 0)
}

/// A removed key disappears from the namespace, its tombstone is reused by the
/// next insert, and a key that probed past the tombstone is still found.
fn str_removal_status() -> Int {
    let map: MapStrInt = MapStrInt.new(8)
    var status: Int = 0
    status = status + insert_code(map.insert("one", 1))
    status = status + insert_code(map.insert("two", 2))
    status = status + insert_code(map.insert("three", 3))
    status = status + check_bool(map.remove("two"), true)
    status = status + check_int(map.len(), 2)
    status = status + check_int(get_value(map.get("two"), 0 - 1), 0 - 1)
    status = status + check_bool(map.remove("two"), false)
    status = status + check_int(map.len(), 2)
    status = status + check_int(insert_code(map.insert("two", 22)), 0)
    status = status + check_int(map.len(), 3)
    status = status + check_int(get_value(map.get("two"), 0 - 1), 22)
    status = status + check_int(get_value(map.get("three"), 0 - 1), 3)
    let freed: Int = map.free()
    return status + check_int(freed, 0)
}

/// The copy contract: mutating the caller's buffer after `insert` leaves the
/// stored key intact. `changed` shares the caller's heap block (a `String` is a
/// 16 byte view), so this fails loudly if the map ever aliases the key.
fn str_key_copy_status() -> Int {
    let map: MapStrInt = MapStrInt.new(8)
    let source: String = concat("al", "pha")
    let status = insert_code(map.insert(source, 5))
    var changed: String = source
    let wrote: Bool = changed.set_byte(0, 98)
    let copied: Int = get_value(map.get("alpha"), 0 - 2)
    let mutated: Int = get_value(map.get(source), 0 - 3)
    let freed: Int = map.free()
    return status + check_bool(wrote, true) + check_int(copied, 5) + check_int(mutated, 0 - 3) + check_int(freed, 0)
}

// --- generic HashMap[K, V] -------------------------------------------------
// The generic container only exists because the hooks are plain function
// values: the language has no trait bounds, so `K` is hashed, compared and
// released by the caller. These hooks are the test-side counterparts; a real
// symbol table passes `std.string`/`std.io` wrappers (see example 170).

fn generic_hash(key: Int) -> Int {
    return hash_int(key)
}

fn generic_equal(left: Int, right: Int) -> Bool {
    return left == right
}

/// Values of a copyable type with no heap resource need no release work.
fn release_int(value: Int) -> Int {
    return 0
}

fn pointer_int(slot: *mut Int) -> Int {
    let missing: *mut Int = none
    if slot == missing {
        return 0 - 1
    }
    return unsafe { *slot }
}

/// 200 generated keys force repeated growth (8 -> 512) and exercise every
/// read/write path on the generic body, including tombstone reuse.
fn generic_int_status() -> Int {
    var status: Int = 0
    var table: HashMap[Int, Int] = HashMap.new(8, generic_hash, generic_equal, release_int, release_int)
    status = status + check_bool(table.is_valid(), true)
    status = status + check_int(table.len(), 0)
    status = status + check_bool(table.is_empty(), true)
    status = status + check_int(table.capacity(), 8)
    status = status + check_int(pointer_int(table.get(7)), 0 - 1)
    status = status + check_bool(table.contains(7), false)

    var index: Int = 0
    while index < 200 {
        status = status + check_insert(table.insert(index, index * 3 + 1), 0)
        index = index + 1
    }
    status = status + check_int(table.len(), 200)
    status = status + check_int(table.tombstones(), 0)
    index = 0
    while index < 200 {
        status = status + check_int(pointer_int(table.get(index)), index * 3 + 1)
        status = status + check_bool(table.contains(index), true)
        index = index + 1
    }

    // 覆盖：状态 1，旧值被替换。
    status = status + check_insert(table.insert(5, 999), 1)
    status = status + check_int(pointer_int(table.get(5)), 999)
    status = status + check_int(table.len(), 200)

    // 删除：值交回调用方，键由释放钩子处理，槽位变成墓碑。
    let removed: Option[Int] = table.remove(7)
    status = status + check_int(get_value(removed, 0 - 1), 7 * 3 + 1)
    status = status + check_int(table.len(), 199)
    status = status + check_int(table.tombstones(), 1)
    status = status + check_int(pointer_int(table.get(7)), 0 - 1)
    let removed_again: Option[Int] = table.remove(7)
    status = status + check_int(get_value(removed_again, 0 - 2), 0 - 2)
    // 删后重插复用墓碑。
    status = status + check_insert(table.insert(7, 400), 0)
    status = status + check_int(table.tombstones(), 0)
    status = status + check_int(table.len(), 200)

    // 遍历与 map.occupied 同口径：live 数量等于 len。
    var live: Int = 0
    var slot: Int = 0
    while slot < table.capacity() {
        let tag: Int = table.slot_tag(slot)
        if tag == 1 {
            live = live + 1
            let key_pointer: *mut Int = table.slot_key_pointer(slot)
            let value_pointer: *mut Int = table.slot_value_pointer(slot)
            let key: Int = pointer_int(key_pointer)
            status = status + check_bool(key >= 0, true)
            status = status + check_bool(key < 200, true)
            status = status + check_bool(pointer_int(value_pointer) >= 0, true)
        }
        slot = slot + 1
    }
    status = status + check_int(live, table.len())
    status = status + check_int(table.clear(), 0)
    status = status + check_int(table.len(), 0)
    status = status + check_int(table.tombstones(), 0)
    status = status + check_int(table.free(), 0)
    return status
}

/// 难分配容量 fail-closed：无效句柄保留钩子，所有操作都不碰内存。
fn generic_hostile_capacity_status() -> Int {
    var status: Int = 0
    var table: HashMap[Int, Int] = HashMap.new(1152921504606846977, generic_hash, generic_equal, release_int, release_int)
    status = status + check_bool(table.is_valid(), false)
    status = status + check_int(table.len(), 0)
    status = status + check_int(pointer_int(table.get(1)), 0 - 1)
    status = status + check_bool(table.contains(1), false)
    status = status + check_insert(table.insert(1, 1), 0 - 1)
    let removed: Option[Int] = table.remove(1)
    status = status + check_int(get_value(removed, 0 - 2), 0 - 2)
    status = status + check_int(table.clear(), 1)
    status = status + check_int(table.free(), 1)
    return status
}

fn text_generic_hash(text: String) -> Int {
    return hash_string(text)
}

fn text_generic_equal(left: String, right: String) -> Bool {
    return string_equals(left, right)
}

/// 释放键：测试只插入 `concat` 生成的堆字符串，直接释放其字节块。
/// 真实程序的对应写法是 `std.io.free_string`（见示例 170）。
fn release_text(text: String) -> Int {
    return hashmap_release(cell(text) as *mut U8)
}

/// 40 个 String 键（堆字节）：insert 接管键的所有权，覆盖/删除/clear/free
/// 都由释放钩子回收；查询用临时键并自行释放。
fn generic_string_status() -> Int {
    var status: Int = 0
    var table: HashMap[String, Int] = HashMap.new(4, text_generic_hash, text_generic_equal, release_text, release_int)
    let prefixes: [String; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"]
    let suffixes: [String; 5] = ["0", "1", "2", "3", "4"]
    var left: Int = 0
    while left < 8 {
        var right: Int = 0
        while right < 5 {
            let key: String = concat(prefixes[left], suffixes[right])
            status = status + check_insert(table.insert(key, left * 5 + right), 0)
            right = right + 1
        }
        left = left + 1
    }
    status = status + check_int(table.len(), 40)
    var verify_left: Int = 0
    while verify_left < 8 {
        var verify_right: Int = 0
        while verify_right < 5 {
            let probe: String = concat(prefixes[verify_left], suffixes[verify_right])
            status = status + check_int(pointer_int(table.get(probe)), verify_left * 5 + verify_right)
            status = status + check_bool(table.contains(probe), true)
            status = status + hashmap_release(cell(probe) as *mut U8)
            verify_right = verify_right + 1
        }
        verify_left = verify_left + 1
    }
    // 覆盖：旧键经释放钩子回收，新键接管槽位。
    let cover_key: String = concat("c", "2")
    status = status + check_insert(table.insert(cover_key, 777), 1)
    // 删除：值交回，键由释放钩子回收。
    let drop_probe: String = concat("e", "1")
    let removed: Option[Int] = table.remove(drop_probe)
    status = status + check_int(get_value(removed, 0 - 1), 4 * 5 + 1)
    status = status + hashmap_release(cell(drop_probe) as *mut U8)
    status = status + check_int(table.len(), 39)
    status = status + check_int(table.clear(), 0)
    status = status + check_int(table.len(), 0)
    status = status + check_int(table.free(), 0)
    return status
}

fn main() -> Int {
    let total = hash_status() + new_status() + insert_status() + capacity_status() + collision_status() + growth_status() + removal_status() + iteration_status() + clear_status() + clustering_status() + hostile_capacity_status() + allocation_failure_status() + free_once_status() + code_status() + str_new_status() + str_insert_status() + str_growth_status() + str_removal_status() + str_key_copy_status() + generic_int_status() + generic_hostile_capacity_status() + generic_string_status()
    return total
}