# C Host Shared-Library FFI Example

The C host loads a Qlang shared library at runtime and resolves `q_add` through
`dlopen`/`dlsym` on macOS/Linux or `LoadLibraryA`/`GetProcAddress` on Windows.
The Qlang module contains internal async helpers, but the exported C ABI is synchronous.

**Status: this example does not build on Windows with MinGW clang.** The `dylib`
link step fails; see Known defect below.

## Layout

- `ql/callback_add.ql`: shared-library source; `q_add` sums an awaited async range.
- `host/main.c`: loads the built library at runtime and resolves `q_add`.
- `host/main.c` calls `q_add(20, 22)` and takes the library path as `argv[1]`.

## Build and run

macOS/Linux (not verified in this environment):

```bash
cargo run -p ql-cli -- build examples/ffi-c-dylib/ql/callback_add.ql --emit dylib --output examples/ffi-c-dylib/build/libcallback_add.so
clang examples/ffi-c-dylib/host/main.c -o examples/ffi-c-dylib/build/ffi-c-dylib-host -ldl
./examples/ffi-c-dylib/build/ffi-c-dylib-host examples/ffi-c-dylib/build/libcallback_add.so
```

On macOS, use the `.dylib` suffix for the library.

Windows PowerShell (**fails** at the first command, see below). Only that first
command was run during verification; the host build and host run below it were not
reached (not verified in this environment):

```powershell
ql build examples/ffi-c-dylib/ql/callback_add.ql --emit dylib --output examples/ffi-c-dylib/build/callback_add.dll
clang examples/ffi-c-dylib/host/main.c -o examples/ffi-c-dylib/build/ffi-c-dylib-host.exe
.\examples\ffi-c-dylib\build\ffi-c-dylib-host.exe .\examples\ffi-c-dylib\build\callback_add.dll
```

## Known defect

On Windows with MinGW clang, the build command above exits 1:

```text
error: toolchain `...\clang.exe` failed with exit code 1: .../ld: cannot find /EXPORT:q_add: No such file or directory
clang: error: linker command failed with exit code 1 (use -v to see invocation)
note: preserved intermediate artifact at `...callback_add.<n>.codegen.ll`
note: preserved intermediate artifact at `...callback_add.<n>.codegen.obj`
```

Root cause: `link_object_to_dynamic_library_with_inputs` in
`crates/ql-driver/src/toolchain.rs` always appends MSVC-style
`-Xlinker /EXPORT:<symbol>` when `cfg!(windows)` holds.
GNU ld treats `/EXPORT:q_add` as an input filename, so linking fails.

A second mismatch: `default_target_triple()` in
`crates/ql-codegen-llvm/src/lib.rs` returns `x86_64-pc-windows-msvc` on every
Windows host. clang then warns `overriding the module target triple with x86_64-w64-windows-gnu`.

This is an open bug on Windows + MinGW. The `dylib` path on macOS/Linux does
not take the `/EXPORT` branch.

## Workarounds

Extract the preserved `.codegen.ll` file, then either:

- Run `clang -shared <ir> -o out.dll -Wl,--export-all-symbols`. This exports `q_add`.
- Pass a `.def` file containing an `EXPORTS` line and `q_add` to clang. This also exports `q_add`.

Both workarounds were verified locally. Neither is wired into the CLI.

## Test status

`crates/ql-cli/tests/ffi.rs` has 5 tests and all 5 pass in this environment
(measured 2026-12-02: `cargo test -p ql-cli --test ffi` -> `5 passed; 0 failed`,
including `ffi_exports_load_from_c_dynamic_harnesses` and `ffi_committed_examples_run`).
An earlier revision of this README recorded those two as failing; that is no longer true.

## Toolchain overrides

The backend emits textual LLVM IR only and does not link `libLLVM`.
`crates/ql-driver/src/toolchain.rs` drives an external `clang` for linked artifacts.
Set `QLANG_CLANG` if `clang` is not discoverable.
