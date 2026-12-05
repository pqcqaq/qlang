---
layout: home

hero:
  name: Qlang
  text: 编译型系统语言
  tagline: 语言目标是自举：用 Qlang 写 Qlang 编译器。当前主线是把源码构建、本地项目、stdlib、LSP 和工具链闭环做稳。
  actions:
    - theme: brand
      text: 自举路线图
      link: /plans/2026-11-29-self-hosting-roadmap
    - theme: alt
      text: 当前支持基线
      link: /roadmap/current-supported-surface
    - theme: alt
      text: 开发计划
      link: /roadmap/development-plan

features:
  - title: 语言目标
    details: 自举。判定分三档：stdlib 自举、前端自举、完全自举。B0 已开工：常量归一化、位运算、窄整数与 `as`、指针与 `none` 四条前置能力已修，其余阻塞项逐条列在路线图里。
  - title: 可用方式
    details: 目前只有源码构建和本地 VSIX。没有 release、Marketplace 或 registry。
  - title: 当前重点
    details: Phase 7 的 runtime/task-handle/Rust interop（并发模型已定型为 `go` + `scope` + 仿射 `Task[T]`，见 [并发模型（规范）](/design/concurrency)），Phase 8 的 package/workspace/`.qi`/dependency tooling，以及自举前置的语言能力。
  - title: 当前边界
    details: 堆分配、字符串读写、可增长集合、文件与进程 I/O 都还没有。完整 workspace LSP 和 generic monomorphization 也还没到位。
  - title: 真相源
    details: 文档与实现冲突时，以 crates、stdlib 和回归测试为准；并发模型例外——以 `/design/concurrency` 规范为准（Status: Accepted）。
---

## 阅读顺序

1. [自举路线图](/plans/2026-11-29-self-hosting-roadmap)：语言目标、当前阻塞项和四阶段。
2. [并发模型（规范）](/design/concurrency)：`go`/`scope`/`Task[T]` 的目标模型、运行时 ABI、S0–S5 分片与迁移。
3. [当前支持基线](/roadmap/current-supported-surface)：能依赖什么，不能依赖什么。
4. [安装与版本配套](/getting-started/install)：怎么构建 `ql`、`qlsp` 和 VSIX。
5. [开发计划](/roadmap/development-plan)：下一步做什么，按什么顺序。
6. [阶段总览](/roadmap/phase-progress)：Phase 1–8 各自到哪一步。
7. [VSCode 插件](/getting-started/vscode-extension)：编辑器侧已有什么能力。
8. [编译器入门](/getting-started/compiler-primer)：术语与分层地图。

## 文档规则

- 入口页只写当前事实、边界和下一步顺序。
- 历史推导放进 `docs/plans/archive/` 或提交历史。
- 用户可见能力必须同时有实现、回归和文档入口。
- 文档未同步时先修文档。实现未落地时写成“未支持”，不写“计划中可用”。
