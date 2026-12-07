// `std.env` smoke test. Run by `ql test stdlib`; 0 = all cases passed, and a
// non-zero sum points at the failed case group (each helper adds distinct
// numbers so a partial failure is still locatable).
//
// The test itself has `main(argc, argv)` so the argv view can be checked for
// real: `ql test` runs the built binary directly, so `argc` is 1 (the
// executable path) and `at(0)` must be a non-empty heap copy.
//
// Ownership is checked the same way the package documents it: every returned
// `String` is released with `std.env.free_string` and the status must be 0;
// a second release of the same block must be refused with 1, and a literal must
// be refused with 1 instead of corrupting the heap.

use std.env.Args as Args
use std.env.args as env_args
use std.env.cwd as cwd
use std.env.free_string as free_string
use std.env.get as get
use std.option.Option as Option
use std.string.adopt as adopt
use std.string.String.{byte_at, cell, is_empty, len}

extern "c" {
    fn _wchdir(path: *const U16) -> Int
    fn MultiByteToWideChar(code_page: Int, flags: Int, source: *const U8, source_length: Int, target: *mut U16, target_length: Int) -> Int
    fn malloc(bytes: Int) -> *mut U8
    fn free(block: *mut U8)
}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// Constant failure status. A bare literal cannot be the tail expression of a
/// match-arm block (the parser wants a call there), so failure arms call this.
fn fail() -> Int {
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// Byte equality. `view().order(other)` is the package's own zero-copy
/// comparison, so this also exercises `String.view` across the test boundary.
fn same_text(left: String, right: String) -> Bool {
    if left.len() != right.len() {
        return false
    }
    let left_bytes = left.cell()
    let right_bytes = right.cell()
    var index = 0
    while index < left.len() {
        let left_byte = unsafe { *(left_bytes + index) }
        let right_byte = unsafe { *(right_bytes + index) }
        if left_byte != right_byte {
            return false
        }
        index = index + 1
    }
    return true
}

/// `"..."` -> fresh UTF-16 block with a NUL, the shape `_wchdir` wants.
fn wide(text: String) -> *mut U16 {
    let length = text.len()
    let units = length + 1
    let raw: *mut U16 = malloc(units * 2) as *mut U16
    let written: Int = MultiByteToWideChar(65001, 0, text.cell(), length, raw, units)
    let stop: *mut U16 = unsafe { raw + written }
    unsafe { *stop = 0; }
    return raw
}

/// `Option.None` case status: a `Some` here is the failure.
fn none_status(value: Option[String]) -> Int {
    return match value {
        Option.Some(text) => {
            free_string(text)
            fail()
        }
        Option.None => 0,
    }
}

/// `argc/argv` view: count matches, `at(0)` is a non-empty heap copy, negative
/// and out-of-range indexes are `None`.
fn args_checks(view: Args, argc: Int) -> Int {
    var failures = 0
    failures = failures + check_bool(view.count() >= 1, true)
    failures = failures + check_int(view.count(), argc)
    failures = failures + none_status(view.at(0 - 1))
    failures = failures + none_status(view.at(view.count()))

    let first_status = match view.at(0) {
        Option.Some(text) => {
            let non_empty = check_bool(text.is_empty(), false)
            let freed = check_int(free_string(text), 0)
            non_empty + freed
        }
        Option.None => 1,
    }
    failures = failures + first_status

    // The same block released twice: the second release must be refused by the
    // ownership gate (1), not crash. The alias is built with `adopt` so both
    // `String` values name the same block without a second allocation.
    let double_status = match view.at(0) {
        Option.Some(text) => {
            let alias = adopt(text.cell() as *mut U8, text.len())
            let first = free_string(text)
            let second = free_string(alias)
            check_int(first, 0) + check_int(second, 1)
        }
        Option.None => 1,
    }
    failures = failures + double_status

    // A literal is static data, never a heap block: the gate refuses it.
    let literal: String = "std.env literal"
    failures = failures + check_int(free_string(literal), 1)
    return failures
}

/// Environment variable reads: a defined non-empty value, case-insensitive
/// lookup, and the four explicit rejections (`missing`, empty name, `=`, NUL).
fn env_checks() -> Int {
    var failures = 0
    let path_status = match get("PATH") {
        Option.Some(text) => {
            let non_empty = check_bool(text.is_empty(), false)
            let freed = check_int(free_string(text), 0)
            non_empty + freed
        }
        Option.None => 1,
    }
    failures = failures + path_status

    let lower = get("Path")
    let upper = get("PATH")
    let case_status = match lower {
        Option.Some(left) => match upper {
            Option.Some(right) => {
                let same = check_bool(same_text(left, right), true)
                let freed_left = check_int(free_string(left), 0)
                let freed_right = check_int(free_string(right), 0)
                same + freed_left + freed_right
            }
            Option.None => {
                free_string(left)
                fail()
            }
        }
        Option.None => 1,
    }
    failures = failures + case_status

    return failures
}

/// Three bytes: `A`, NUL, `B` -- a name the package rejects before touching
/// the CRT (a C string would silently stop at the NUL).
fn nul_name_block() -> *mut U8 {
    let block: *mut U8 = malloc(3)
    unsafe { *(block + 0) = 65; }
    unsafe { *(block + 1) = 0; }
    unsafe { *(block + 2) = 66; }
    return block
}

fn missing_checks() -> Int {
    var failures = 0
    failures = failures + none_status(get("QL_STDLIB_ENV_SMOKE_MISSING_216"))
    failures = failures + none_status(get(""))
    failures = failures + none_status(get("PATH=1"))
    let nul_name = adopt(nul_name_block(), 3)
    failures = failures + none_status(get(nul_name))
    return failures
}

/// `cwd`: a non-empty absolute path in its own heap block; two consecutive
/// calls agree and both releases are accepted.
fn cwd_checks() -> Int {
    let first_status = match cwd() {
        Option.Some(text) => {
            let non_empty = check_bool(text.is_empty(), false)
            // Byte 1 is ':' for a drive-absolute Windows path.
            let absolute = match text.byte_at(1) {
                Option.Some(value) => check_int(value, 58),
                Option.None => 1,
            }
            let freed = check_int(free_string(text), 0)
            non_empty + absolute + freed
        }
        Option.None => 1,
    }

    let first = cwd()
    let second = cwd()
    let stable = match first {
        Option.Some(left) => match second {
            Option.Some(right) => {
                let same = check_bool(same_text(left, right), true)
                let freed_left = check_int(free_string(left), 0)
                let freed_right = check_int(free_string(right), 0)
                same + freed_left + freed_right
            }
            Option.None => {
                free_string(left)
                fail()
            }
        },
        Option.None => 1,
    }
    return first_status + stable
}

/// `_wchdir` sanity: the reported cwd really follows the process, and the
/// original directory can be restored afterwards. Uses the same `wide` helper
/// the package uses, so a wrong UTF-16 conversion shows up here too.
fn chdir_status() -> Int {
    let before_option = cwd()
    let before: String = match before_option {
        Option.Some(text) => text,
        Option.None => "",
    }
    if before.is_empty() {
        return 1
    }

    var failures = 0
    let parent: *mut U16 = wide("..")
    let changed = _wchdir(parent)
    free(parent as *mut U8)
    if changed != 0 {
        failures = failures + 8
    } else {
        let after_option = cwd()
        let after_status = match after_option {
            Option.Some(text) => {
                let moved = check_bool(same_text(before, text), false)
                let freed = check_int(free_string(text), 0)
                moved + freed
            }
            Option.None => 4,
        }
        failures = failures + after_status
    }

    let restore: *mut U16 = wide(before)
    let restored = _wchdir(restore)
    free(restore as *mut U8)
    failures = failures + check_int(restored, 0)
    failures = failures + check_int(free_string(before), 0)
    return failures
}

fn main(argc: Int, argv: *mut *mut U8) -> Int {
    let view: Args = env_args(argc, argv)
    return args_checks(view, argc) + env_checks() + missing_checks() + cwd_checks() + chdir_status()
}
