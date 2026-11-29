# C Host FFI Example

A C host calls two Qlang `extern "c"` exports. The Qlang module calls back into
two C-provided `extern "C"` functions.

## Layout

- `ql/callback_add.ql`: library source, built as a `staticlib`; it has no `main`.
- `host/main.c`: provides `q_host_add` and `q_host_multiply`, and calls `q_add_two` and `q_scale`.
- `host/main.c` includes `"callback_add.ffi.h"`, the header written by `--header-output`.

## Build and run

Verified on Windows with MinGW clang 18.1.5:

```powershell
ql build examples/ffi-c/ql/callback_add.ql --emit staticlib --output examples/ffi-c/build/callback_add.lib --header-surface both --header-output examples/ffi-c/build/callback_add.ffi.h
clang -DQLANG_STATIC -I examples/ffi-c/build examples/ffi-c/host/main.c examples/ffi-c/build/callback_add.lib -o examples/ffi-c/build/ffi-c-host.exe
.\examples\ffi-c\build\ffi-c-host.exe
```

Expected output:

```text
q_add_two(40) = 42
q_scale(6, 7) = 42
```

The host exits with status 0.

## Options used here

- `--emit staticlib` produces a static archive.
- `--header` works only with `--emit dylib` and `--emit staticlib`.
- Any other `--emit` value is rejected with ``build-side C header generation only supports `dylib` and `staticlib`, found `llvm-ir` ``.
- `--header-surface` takes `exports`, `imports`, or `both`.
- `--output` and `-o` are equivalent.

`ql build` emits only LLVM IR unless you pass `--emit`. Use `--emit exe` for an executable.

## Linking against the header on Windows

The generated header defines `QLANG_API` once and prefixes every exported
declaration with it. On Windows the macro expands to
`__declspec(dllimport)` unless you pick another linkage:

- Static archives need `-DQLANG_STATIC`, otherwise the host compiles calls
  through the import table and the link fails with
  ``undefined reference to `__imp_q_add_two` ``.
- A DLL consumer keeps the default branch and loads the import library that
  sits next to the DLL.
- Building the library itself uses `-DQLANG_BUILDING`, which selects
  `__declspec(dllexport)`.

On other targets the macro expands to nothing, so no define is required.

A DLL consumer must also place the DLL where the loader looks for it. The
PE import table records the emitted file name, which includes the codegen
suffix (for example `callback_add.<hash>.codegen.dll`), not the name you
passed to `--output`.

## Platform notes

On macOS/Linux, name the archive `libcallback_add.a` instead of `callback_add.lib`
(not verified in this environment).

## Toolchain overrides

The backend does not link `libLLVM`; it emits textual LLVM IR only.
`crates/ql-driver/src/toolchain.rs` calls an external `clang` for `obj`, `exe`, `dylib`, and `staticlib`.
`staticlib` archives are built with `llvm-ar` or `llvm-lib`.
Set `QLANG_CLANG`, `QLANG_AR`, or `QLANG_AR_STYLE` if these tools are not discoverable.
