# Phase 7 Next Priorities Snapshot

> Historical snapshot from 2026-03-28. This is not the current roadmap.
>
> 最后同步：2026-11-29。

## Status

The original Tasks 1-5 have landed or been superseded by later Phase 7 work.

Current sources of truth:

- [阶段总览](/roadmap/phase-progress)
- [开发计划](/roadmap/development-plan)
- [当前支持基线](/roadmap/current-supported-surface)
- [Phase 7 并发、异步与 Rust 互操作](/plans/phase-7-concurrency-and-rust-interop)

## Original intent

This snapshot captured the first Phase 7 priority order:

- lock projected task-handle behavior
- make task-handle ownership projection-sensitive
- open conservative projection write / reinit paths
- land the first `for await` staticlib slice
- evaluate the first async `dylib` slice

## Current reading

Keep this file only when auditing why Phase 7 chose a conservative async/runtime order. Do not treat it as an active implementation plan.

## Fact check (2026-11-29)

- task-handle ownership is projection-sensitive: `MovePathSegment` covers field, tuple index, array index and dynamic array index (`crates/ql-borrowck/src/moves.rs:18`).
- generic field / index projection is still rejected by codegen (`crates/ql-codegen-llvm/src/emitter.rs:5764`、`:5809`).
- the async `dylib` slice has test coverage (`crates/ql-cli/tests/codegen_executable_dylibs.rs:72-160`), and linking on Windows + MinGW is now fixed: exports used to emit MSVC syntax `ld: cannot find /EXPORT:q_add`; `crates/ql-driver/src/toolchain.rs:192` (`windows_export_arguments`) now splits by toolchain and MinGW gets a `<stem>.export.def` module definition file (`:701`).
- `for await` is buildable; iterable shapes are limited to known-length `Array` / `Tuple` (`crates/ql-codegen-llvm/src/shapes.rs:140-143`).

Remaining work: generic backend still rejects generic functions (`crates/ql-codegen-llvm/src/emitter.rs:885`).
