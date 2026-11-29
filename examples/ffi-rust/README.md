# Rust Host FFI Example

A Cargo host links a Qlang `staticlib` and calls its `extern "c"` exports.
The Qlang module calls back into two Rust-provided `extern "C"` functions.

## Layout

- `ql/callback_add.ql`: library source, built as a `staticlib`; it has no `main`.
- `host/build.rs`: runs `ql build` and emits the link directives.
- `host/src/main.rs`: provides `q_host_add` and `q_host_multiply` as `#[no_mangle] pub extern "C"`.
- `host/src/main.rs` also declares `q_add_two` and `q_scale` in `unsafe extern "C"` blocks.

## Build and run

Verified on Windows:

```powershell
$env:QLANG_BIN = (Resolve-Path .\target\debug\ql.exe)
cargo run --manifest-path examples/ffi-rust/host/Cargo.toml
```

Expected output:

```text
q_add_two(40) = 42
q_scale(6, 7) = 42
```

The host exits with status 0.
`cargo run` also prints one `unused_doc_comments` warning for `///` comments on
the extern block. This warning is harmless.

On macOS/Linux the same `cargo run` command applies, with `QLANG_BIN` passed
inline instead of through `$env:` (not verified in this environment).

## How build.rs links the library

- `build.rs` reads `QLANG_BIN`, which defaults to `ql`.
- It runs `ql build <ql source> --emit staticlib --output <OUT_DIR>/ffi_rust_example.lib`.
- On non-Windows hosts the output name is `libffi_rust_example.a`.
- It then emits `cargo:rustc-link-search=native=<OUT_DIR>` and `cargo:rustc-link-lib=static=ffi_rust_example`.
- It declares `cargo:rerun-if-env-changed` for `QLANG_BIN`, `QLANG_AR`, and `QLANG_AR_STYLE`.

`host/Cargo.toml` is a standalone package with its own empty `[workspace]` table.

## Options used here

- `--emit staticlib` produces a static archive.
- `--output` and `-o` are equivalent.
- `ql build` emits only LLVM IR unless you pass `--emit`.

## Toolchain overrides

The backend emits textual LLVM IR only and does not link `libLLVM`.
`crates/ql-driver/src/toolchain.rs` drives an external `clang` for linked artifacts.
`staticlib` archives are built with `llvm-ar` or `llvm-lib`.
Set `QLANG_AR` or `QLANG_AR_STYLE` if the archive tool is not discoverable.
