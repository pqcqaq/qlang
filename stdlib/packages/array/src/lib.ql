package std.array

use std.memory.block_is_owned as block_is_owned
use std.option.Option as Option

pub fn len[T, N](values: [T; N]) -> Int {
    return N
}

pub fn is_empty[T, N](values: [T; N]) -> Bool {
    return N == 0
}

/// `at` reports an out of range index as `Option.None`: a fallback parameter
/// could not tell "the index missed" from "the element equals the fallback".
pub fn at[T, N](values: [T; N], index: Int) -> Option[T] {
    if index < 0 {
        return Option.None
    }
    var current_index = 0
    for value in values {
        if current_index == index {
            return Option.Some(value)
        };
        current_index = current_index + 1
    }
    return Option.None
}

pub fn contains[T, N](values: [T; N], needle: T) -> Bool {
    for value in values {
        if value == needle {
            return true
        }
    }
    return false
}

/// `index_of` reports "this array holds no such element" as `Option.None`,
/// the same shape `at` uses: `-1` was a position the type said was a
/// position, and a caller that forgot to test it indexed with it.
pub fn index_of[T, N](values: [T; N], needle: T) -> Option[Int] {
    var index = 0
    for value in values {
        if value == needle {
            return Option.Some(index)
        };
        index = index + 1
    }
    return Option.None
}

pub fn count[T, N](values: [T; N], needle: T) -> Int {
    var matches = 0
    for value in values {
        if value == needle {
            matches = matches + 1
        }
    }
    return matches
}

pub fn any[T, N](values: [T; N], matches: (T) -> Bool) -> Bool {
    for value in values {
        if matches(value) {
            return true
        }
    }
    return false
}

pub fn all[T, N](values: [T; N], matches: (T) -> Bool) -> Bool {
    for value in values {
        if !matches(value) {
            return false
        }
    }
    return true
}

pub fn reverse[T, N](values: [T; N]) -> [T; N] {
    var result = values
    var index = 0
    for value in values {
        result[index] = values[N - index - 1];
        index = index + 1
    }
    return result
}

/// `sort` orders a copy with a caller supplied comparator, so one function
/// serves every element type.
pub fn sort[T, N](values: [T; N], before: (T, T) -> Bool) -> [T; N] {
    var ordered = values
    var outer = 0
    while outer < N {
        var inner = outer + 1
        while inner < N {
            if before(ordered[inner], ordered[outer]) {
                let current = ordered[outer]
                ordered[outer] = ordered[inner];
                ordered[inner] = current
            };
            inner = inner + 1
        }
        outer = outer + 1
    }
    return ordered
}

extern "c" {
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
}

/// The allocator stays non-generic so that a generic container body only ever
/// calls a concrete function: bridging a generic body into a dependent package
/// can forward concrete helpers, but it cannot forward an extern declaration.
pub fn vec_alloc(bytes: Int) -> *mut U8 {
    let empty: *mut U8 = none
    return realloc(empty, bytes)
}

/// Releases the store that `vec_alloc` returned. `0` = freed (or `block` was
/// null); a non-zero status means the release was **refused** and the memory
/// was not touched: the store is not a live block of the process heap, or it was
/// already released. `Vec.free` takes `move self` and forwards here, so the
/// method surface cannot double free; a stale or forged `Vec` value that still
/// holds the released store reaches this entry point and is refused safely.
pub fn vec_release(block: *mut U8) -> Int {
    let empty: *mut U8 = none
    if block == empty {
        return 0
    }
    // 闸门：与 std.io.free_string / std.memory.release_bytes 共用同一个
    // `block_is_owned`（Win32 实现与限制的说明都在 std.memory 那里）。查不出
    // "这是本进程堆的存活块"就拒绝并原样返回，绝不把非法指针交给 CRT free。
    let owned: Int = block_is_owned(block)
    if owned == 0 {
        return 1
    }
    free(block)
    return 0
}

/// `Vec[T]` is a growable array over one heap block: `store` points at the
/// elements, `length` is how many of them are live and `slots` is how many
/// the block has room for. The third field is called `slots` rather than
/// `capacity` because a field and the `capacity(&self)` reader below cannot
/// share a name inside this `impl`: `self.capacity` resolved to the method's
/// `() -> Int` and four `push` lines stopped type checking.
pub struct Vec[T] {
    store: *mut T,
    length: Int,
    slots: Int,
}

/// The surface is methods, and the receiver says what each one does to the
/// vector: `new` constructs, readers take `&self` (a borrow, so the call site
/// needs no `var` binding), `set` / `push` / `pop` / `clear` take `var self`
/// and write the caller's vector in place, and `free` takes `move self` so a
/// second release of the same binding is a compile error rather than a double
/// free. The mutators returning `Void` is deliberate: `values = vec_push(values,
/// x)` rebuilt and reassigned a three-field struct per push, and a `Void`
/// answer cannot be mistaken for the vector.
///
/// `free` stays an explicit call: a generic `impl Drop for Vec[T]` is not
/// available yet (two instantiations silently lose one destructor call), so the
/// release is `values.free()` and the compiler will not do it.
impl[T] Vec[T] {
    pub fn new(capacity: Int) -> Vec[T] {
        let empty: *mut T = none
        var store: *mut T = empty
        var capacity_now: Int = 0
        if capacity > 0 {
            let raw: *mut U8 = vec_alloc(sizeof(T) * capacity)
            store = raw as *mut T
            capacity_now = capacity
        }
        return Vec { store: store, length: 0, slots: capacity_now }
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

    /// `None` when `index` is outside the current length, so a caller cannot
    /// add a position and the absence of one up in one sum.
    pub fn at(&self, index: Int) -> Option[T] {
        if index < 0 {
            return Option.None
        }
        if index >= self.length {
            return Option.None
        }
        let slot: *mut T = unsafe {
            self.store + index
        }
        return Option.Some(unsafe { *slot })
    }

    /// Writes one element in place and reports whether it landed: `false` when
    /// `index` is outside the current length. It never grows the vector.
    pub fn set(var self, index: Int, value: T) -> Bool {
        if index < 0 {
            return false
        }
        if index >= self.length {
            return false
        }
        let slot: *mut T = unsafe {
            self.store + index
        }
        unsafe {
            *slot = value;
        }
        return true
    }

    /// Appending grows geometrically: the capacity starts at four and doubles,
    /// and the elements already stored are copied into the larger block.
    pub fn push(var self, value: T) -> Void {
        if self.length >= self.slots {
            let wanted: Int = if self.slots < 4 {
                4
            } else {
                self.slots * 2
            }
            let raw: *mut U8 = vec_alloc(sizeof(T) * wanted)
            let grown: *mut T = raw as *mut T
            var index: Int = 0
            while index < self.length {
                let source_slot: *mut T = unsafe {
                    self.store + index
                }
                let destination_slot: *mut T = unsafe {
                    grown + index
                }
                let element: T = unsafe {
                    *source_slot
                }
                unsafe {
                    *destination_slot = element;
                }
                index = index + 1
            }
            self.store = grown
            self.slots = wanted
        }
        let slot: *mut T = unsafe {
            self.store + self.length
        }
        unsafe {
            *slot = value;
        }
        self.length = self.length + 1
        return
    }

    /// Removes and returns the last element; `None` on an empty vector. The
    /// block is kept, so a later `push` reuses the capacity.
    pub fn pop(var self) -> Option[T] {
        if self.length == 0 {
            return Option.None
        }
        let slot: *mut T = unsafe {
            self.store + self.length - 1
        }
        let element: T = unsafe { *slot }
        self.length = self.length - 1
        return Option.Some(element)
    }

    /// Keeps the block and its capacity; only the length returns to zero.
    pub fn clear(var self) -> Void {
        self.length = 0
        return
    }

    /// Releases the block. `move self` consumes the binding, so a second
    /// `free` on the same binding is a compile error instead of a double free.
    pub fn free(move self) -> Void {
        let empty: *mut T = none
        if self.store == empty {
            return
        }
        let raw: *mut U8 = self.store as *mut U8
        vec_release(raw)
        return
    }
}
