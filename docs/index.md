---
layout: home

hero:
  name: Qlang
  text: 编译型系统语言
  tagline: 当前主线是把源码构建、本地项目、stdlib、LSP 和工具链闭环做稳。
  actions:
    - theme: brand
      text: 当前支持基线
      link: /roadmap/current-supported-surface
    - theme: alt
      text: 开发计划
      link: /roadmap/development-plan

features:
  - title: 可用方式
    details: 目前只有源码构建和本地 VSIX。没有 release、Marketplace 或 registry。
  - title: 当前重点
    details: Phase 7 的 async/runtime/task-handle/Rust interop，和 Phase 8 的 package/workspace/`.qi`/dependency tooling。
  - title: 当前边界
    details: 完整 workspace LSP、完整 generic monomorphization 和 dependency-aware backend 都还没到位。
  - title: 真相源
    details: 文档与实现冲突时，以 crates、stdlib 和回归测试为准。
---

## 阅读顺序

1. [当前支持基线](/roadmap/current-supported-surface)：能依赖什么，不能依赖什么。
2. [安装与版本配套](/getting-started/install)：怎么构建 `ql`、`qlsp` 和 VSIX。
3. [开发计划](/roadmap/development-plan)：下一步做什么，按什么顺序。
4. [阶段总览](/roadmap/phase-progress)：Phase 1–8 各自到哪一步。
5. [VSCode 插件](/getting-started/vscode-extension)：编辑器侧已有什么能力。
6. [编译器入门](/getting-started/compiler-primer)：术语与分层地图。

## 文档规则

- 入口页只写当前事实、边界和下一步顺序。
- 历史推导放进 `docs/plans/archive/` 或提交历史。
- 用户可见能力必须同时有实现、回归和文档入口。
- 文档未同步时先修文档。实现未落地时写成“未支持”，不写“计划中可用”。
