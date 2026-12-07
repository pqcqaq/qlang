// Self check for the SHA-256 helper in `src/dump.ql`.
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions. The expected digests are the published FIPS 180-4 / RFC 6234
// vectors (empty message, `abc`, `abcdbcdec...`, one million `a`s) plus the
// `.NET SHA256` values for the lengths that exercise the message-padding
// boundary (55-65 and 119-120 bytes), so a wrong block count, a wrong length
// field or a wrong tail byte all show up here.
//
// The digest is lowercase hex and covers the raw bytes verbatim.

use selfhost.frontend.sha256_hex as sha256_hex
use std.io.free_string as free_string
use std.string.String.{repeat}

fn check(condition: Bool) -> Int {
    if condition {
        return 0
    }
    return 1
}

/// Compare the rendered digest with `expected` and release only the digest:
/// the expected side is a literal the caller keeps, never a fresh allocation.
fn same(actual: String, expected: String) -> Int {
    let equal: Bool = actual == expected
    let freed_actual: Int = free_string(actual)
    return check(equal)
}

/// Hash one message and compare with the 64 lowercase hex digits in `expected`.
fn check_vector(text: String, expected: String) -> Int {
    let actual: String = sha256_hex(text)
    return same(actual, expected)
}

/// Hash `count` copies of `a`; the repeated message is a scratch buffer that
/// the call borrows, so the digest is the only allocation compared.
fn check_repeated(count: Int, expected: String) -> Int {
    let message: String = "a".repeat(count)
    return same(sha256_hex(message), expected)
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_vector("", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    failures = failures + check_vector("abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    failures = failures + check_vector("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq", "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
    failures = failures + check_repeated(55, "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318")
    failures = failures + check_repeated(56, "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a")
    failures = failures + check_repeated(57, "f13b2d724659eb3bf47f2dd6af1accc87b81f09f59f2b75e5c0bed6589dfe8c6")
    failures = failures + check_repeated(63, "7d3e74a05d7db15bce4ad9ec0658ea98e3f06eeecf16b4c6fff2da457ddc2f34")
    failures = failures + check_repeated(64, "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb")
    failures = failures + check_repeated(65, "635361c48bb9eab14198e76ea8ab7f1a41685d6ad62aa9146d301d4f17eb0ae0")
    failures = failures + check_repeated(119, "31eba51c313a5c08226adf18d4a359cfdfd8d2e816b13f4af952f7ea6584dcfb")
    failures = failures + check_repeated(120, "2f3d335432c70b580af0e8e1b3674a7c020d683aa5f73aaaedfdc55af904c21c")
    failures = failures + check_repeated(1000, "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3")
    failures = failures + check_repeated(1000000, "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
    return failures
}
