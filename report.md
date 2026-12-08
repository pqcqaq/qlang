# tbridge 修复报告（task-306）

## 根因（file:line）
`ql test <pkg>` 把测试文件编译为独立 exe，桥集合只有「被测包 + 其 qlang.toml 声明依赖的闭包」：
- `crates/ql-cli/src/project_target_build_prep.rs:101-151`（`prepare_project_test_target_build`）用 `select_project_build_plan_root_members([manifest_path])` → `resolve_project_build_plan_members` 得到 build plan / 链接输入；
- `crates/ql-cli/src/dependency_bridge_package_under_test.rs:21` 只为被测包自身镜像声明；
- 直接依赖桥（`dependency_bridge_imports.rs` / `dependency_bridge_extern_declarations.rs`）只扫声明依赖的 `.qi` 闭包。
测试文件 import 的 `std.memory` / `std.io` 不在该闭包内：HIR 能解析 import（`ql check` 通过），但 LLVM 后端 lower imported value 时无本地声明 → `imported value lowering ... has no declaration in this module`。

对照：普通 `ql build` 对未声明依赖的 import 同样报该错（探针见下），差异不在 exe/test 路径本身，而在 test-unit 需要 test-only 可见性；普通 build 的集合/诊断保持不动。

## 方案与理由（仅 test-unit 路径）
1. 新增 `crates/ql-cli/src/test_unit_dependency_visibility.rs`（125 行）：解析测试源码的 `use`，找出 workspace 内被测试文件 import、但不在被测包声明闭包里的 member（按 package 名 segments 前缀匹配，支持 group import）；另提供跨测试目标的并集。
2. `project_target_build_prep.rs`（+21/-3）：test 路径先读源码 → 额外 member 并入 plan（其 Library 因此进入链接输入）→ 用 package-under-test 桥镜像这些 member，使 imported value 获得本地 extern 声明与别名。
3. `test_pipeline.rs`（+30/-1）：`execute_test_targets` 汇总所有测试目标的额外 member，先 `prepare_reference_interfaces_for_manifests` 发布其引用接口，再并入 `selected_members`，使其库在依赖/测试包构建阶段被构建（带 public export wrapper）。
理由：复用被测包既有桥渲染器与链接顺序语义，改动集中在 test-unit 两个入口，不改普通 build 的集合推导；直接依赖桥的签名/语义不动。

## 探针（prebuilt `F:\qlang-patches\tester\ql.exe`，未编译本仓）
- 复制 stdlib 工作区后 `ql test .`：36 passed, 4 failed，含 `string_adopt` / `printer_edges`；错误原文 `LLVM IR backend foundation does not support imported value lowering yet: std.memory.alloc_bytes ... has no declaration in this module`。
- 最小包（仅声明 `std.string`，src import `std.memory`/`std.io`）：`ql build .` 报同款 `std.memory.alloc_bytes has no declaration in this module`；`ql check .` 通过（check 不做 lowering）→ 根因是桥/链接可见性。

## 交付
- commit `19c640d9`（base `5478804f`，分支 `tbridge`）：4 files, +174/-3（含本报告）。
- 补丁 `F:\qlang-patches\tbridge\tbridge.patch`，已在 `5478804f` 的干净 worktree 上 `git apply --check` 通过。

## tester 命令
1. 在 worktree（或从 5478804f 应用补丁）编译 ql。
2. `cd F:\qlang-wt\stdlibtests && ql test stdlib` → `string_adopt` / `printer_edges` 转绿（#4/#5 测试 bug、#3 泛型 detach 不在本任务）。
3. `cargo test -p ql-cli`（`project_test/*` 不回归）。
4. `ql test selfhost/frontend` → 12/12。

## 风险/未覆盖
- 本会话零编译：代码只经 `rustfmt --check` 解析校验（无语法错误），类型/借用问题需 tester 首次编译确认（预计只需小修）。
- 只桥「测试源码直接 import 的 workspace member」；其签名类型若来自非 workspace 传递包，仍无声明（保留原诊断）。
- 两个额外 member 暴露同名裸符号时可能重复声明（无跨 member 冲突检查，现有测试生态未见）。
- 额外 member 无 Library 目标时无法链接；相关 test 运行会多编译几个包（性能略增）。
