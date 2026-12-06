# 设计稿总览

> 最后同步：2026-12-06

`docs/plans/` 记录阶段设计和历史切片。它不记录当前状态。

当前状态只看：

- [当前支持基线](/roadmap/current-supported-surface)
- [开发计划](/roadmap/development-plan)
- [阶段总览](/roadmap/phase-progress)

## 活跃计划

这几份还在指导当前工作，都对应侧栏里的条目：

- [自举路线图](/plans/2026-11-29-self-hosting-roadmap)
- [String 所有权计划](/plans/2026-12-05-string-ownership-plan)
- [LSP TypeScript parity](/plans/2026-05-01-lsp-typescript-parity-roadmap)
- [Stdlib generics and collections](/plans/2026-05-02-stdlib-generics-and-collections-roadmap)
- [Phase 7 并发、异步与 Rust 互操作](/plans/phase-7-concurrency-and-rust-interop)
- [Phase 8 `.qi` 接口产物与 Cross-File LSP](/plans/2026-04-05-phase8-interface-artifacts-and-cross-file-lsp)

> Phase 7 的 async 部分已被 [并发模型（规范）](/design/concurrency) 取代（2026-12-06）：新模型是 `go` + `scope` + 仿射 `Task[T]`，S2 删除 `async`/`await`/`spawn`/`for await` 与 6 个旧的 `qlrt_async_*` 钩子。

## 已合并阶段稿

这些阶段已经收口，留作设计依据：

- [Phase 0 设计冻结](/plans/phase-0-design-freeze)
- [Phase 2 语义与类型检查](/plans/phase-2-semantic-and-typing)
- [Phase 3 MIR 与所有权](/plans/phase-3-mir-and-ownership)
- [Phase 4 LLVM 后端与产物](/plans/phase-4-backend-and-artifacts)
- [Phase 5 C FFI 与宿主互操作](/plans/phase-5-ffi-and-c-abi)
- [Phase 6 LSP 与编辑器语义](/plans/phase-6-lsp-and-editor-experience)

## 历史快照

这三份自述为 historical snapshot，不作为当前计划，也不在侧栏列出：

- [Phase 7 Next Priorities（2026-03-28）](/plans/2026-03-28-phase-7-next-priorities)
- [Phase 7 P7.2 Runtime And Interop（2026-03-29）](/plans/2026-03-29-phase-7-p7.2-runtime-and-interop)
- [Phase 7 P7.4 Next Execution（2026-03-30）](/plans/2026-03-30-phase-7-p7.4-next-execution)

## 归档

按日切片只用于追溯决策：

- [plans archive](/plans/archive/index)
- [roadmap archive](/roadmap/archive/index)
