# 语言就绪度审计（2026-12-08）

> 目的：回答「语言能力是否已经完善、真实测试是否补全，能否保证自举顺利进行」。
> 口径：只写实测事实；每条结论带证据路径与实测日期。本文是审计记录，不是路线图。
> **2026-12-08 傍晚订正**：语料/测试规模按最终冻结口径（882 条）与 B38b 复验重写；§5/§6/§7 的已解决项改为「已解决 + 证据」。无法在本 worktree 复跑的项标「未实测」。

## 1. 结论

- **前端自举（B1）已达成**：`selfhost/frontend`（Qlang 写的 tokens/span/ast/hir 四阶段）在冻结语料上与 Rust oracle **逐字节一致**——**882 个文件（860 `.ql` + 22 `.qi`）× 4 阶段 = 3528/3528 PASS，0 diff / 0 known / 0 error**（2026-12-08 B38b，main `bf28e6b9`；B36 在 `9518e509` 以旧口径 3452/3452 全绿，连续两轮提交态复验）。harness `tools/frontend-diff.ps1` 的 **hir stage 已接线**（不再是 unavailable stub），T0 `-Stage all` = **124/124**（31×4，qlf `06d55084…`）。
- **语言能力「对 B1 够用」已证实，但「全部完善」未成立**：B2 所需的能力缺口仍有清单（§4），其中所有权/析构的 P2 backlog 是 B2 的硬前提。P2a（枚举 drop glue，M6a `0c61131b`）**已落地**；临时值析构的最后一个实测缺口（语句位无 else `if` 的 then 分支尾临时值）已由 p2temp 修复（`b8c5c15b`，2026-12-08），`docs/design/destructors.md` 第一百一十九行同步改写。
- **真实测试已补到冻结口径**：IR 孤儿 fixture 在 main `309838a1`/`ef5e7088` 收口、本次新增语料不变式守卫（`a203ba8f`）；UI 负例 52 对（task-299 uidiag 已交付，`5c824348` 的等价提交 `2be0dc83` 已在 base 祖先链上；跨包 Drop 由 crates 侧工程测试覆盖）；stdlib 深测试（task-301）已把 `ql test stdlib` 从 32 推到 **40/40**；`ql test selfhost/frontend` **12/12**；cargo 全量基线由 tester B38 报告，**本 worktree 零编译不重跑（未实测）**。
- **提交态复验（B37，main `eb40dab5`）**：语料 CheckOnly PASS（863 条，hash/missing/extra 全 0）；全量差分 3452/3452 绿（91.7s）；T1 `.stderr` 47/47 EXACT；`ql test stdlib` 32/32；`ql test selfhost/frontend` 12/12；`ql check selfhost/frontend` exit 0 / 0 error。**B38b 在 882 口径上重跑 T4 = 3528/3528**（见 §5）。

## 2. 前端四阶段对齐（B1 出口）

| stage | 判据 | 结果 |
|---|---|---|
| tokens | oracle vs qlf stdout 逐字节 | PASS（T0 全绿；parser.ql 60s 超时问题已由 spanperf 缓存修复，0.48s） |
| span | 同上 | PASS |
| ast | 同上（含 `.qi` 接口形态、body-less fn span、unsafe 关键字 span） | PASS（AST T0 93/93 起点，全量 3528/3528） |
| hir | 同上（item id 分配、GenericParam、guardless arm、enum extern 旗标、长路径诊断） | PASS（**hir stage 已接线**：T0 31/31、`-Stage all` 124/124，qlf `06d55084…`） |

语料：**882 条**（T0 31 / T1 52 / T2 297 / T3 104 / T4 398；**860 `.ql` + 22 `.qi`**），锁文件 `tools/frontend-corpus.lock`，完整性校验 entries/hash-mismatch/missing/extra 全 0；口径由 `crates/ql-cli/tests/frontend_corpus_lock.rs` 钉住（逐行 sha256 + 分层 + 排序规则）。harness：`tools/frontend-diff.ps1`（`-Tier`/`-Stage`，hir 已接线）；B38b 全量差分 **3528/3528**（`bf28e6b9` 提交信息、`tools/README.md` B38b 段）。

## 3. 语言能力矩阵（B2 视角）

| 能力 | 状态 | 证据 |
|---|---|---|
| 词法/语法/模式（或、元组、范围模式） | 可用 | 语料 T0/T1/T2；`tests/ui` 52 对 |
| 泛型（函数/impl/extend、长度泛型、延迟实例化） | 可用（单包 + `.qi` 跨包部分） | W2；`stdlib/packages/array` Vec；跨包数组 extend 仍缺 |
| 操作符协议 | 可用 | 语料 `operator_protocol*`；M4（`crates/ql-typeck/tests/operator_protocol.rs` 26 条） |
| 闭包（捕获/逃逸诊断、Callable 16B ABI） | 可用（P2a/P2a.1） | `fixtures/codegen/pass/callable_*`、`codegen_affine_closure_diagnostics.rs` |
| Blob/切片（`StringView` 等） | 可用 | `stdlib/packages/string/src/lib.ql:131` 的 `pub struct StringView`（`cda4cc54`/`e34c3d83`）；语料跨包用例 |
| unsafe/裸指针（取址、写穿、偏移、越界 trap） | 可用 | 指针系 executable_examples 与 IR goldens |
| 并发（go/scope/Task/chan/atomic/mutex/parker；M:1） | 可用（S4/S5；M:N 不实施） | ABI v1.6；`std.task`/`std.chan` |
| 裸机（thumbv7m、QEMU、MPU/MMIO） | 可用 | S5.3a/b；`platform/` |
| I/O 与长路径（Windows `\\?\`、IOCP、post-1.6） | 可用（2026-12-08 起补只读句柄 flush=Ok 空操作，`f0188a82`） | `stdlib/packages/{io,fs}/tests/long_path.ql`（274 字节路径，2026-12-08） |
| 错误处理（Result/Option/`?`） | 可用（`?` 已真实传播，含跨包；剩余边界见 §4.2） | `project_check_dependency_question_mark.rs`、`codegen_cleanup_question_marks.rs` |
| 所有权/Drop（move self、跨包 Drop、泛型 Drop、枚举 drop glue） | **大部分收口**：P2a/P2b（G7 重赋值、M6b 临时值）已落地；字面量纪律/`&T` 参数仍缺 | §4.1 |
| trait 系统 | 仅直接 trait method 调用（无完整 solver） | roadmap「未支持」 |
| effect system / 完整 M:N 调度 / 语言级容器 | **未支持**（不在 B1 前提内） | roadmap「未支持」 |

## 4. 缺口清单（按对自举的影响排序）

### 4.1 P2 所有权/析构 backlog（task-296，B2 硬前提）——**已解决项标状态**
- enum 的 drop glue（跨包 + 泛型实例）：**已解决**（M6a `0c61131b`，2026-12-08 前即 main 祖先）。`collect_owning_items` 遍历 `ItemKind::Enum` 变体字段（`crates/ql-typeck/src/drop_impl.rs`），codegen 按 tag 生成 per-variant glue，`match` 按值搬 payload 被 borrowck 拒；p2enum 10 组 prebuilt 探针复验全部正确（逐 variant 析构、`?` 早退、泛型/跨包/嵌套枚举、重赋值、数组元组内枚举）。验收：`ramdon_tests/executable_examples/177_sync_enum_payload_drop_scope_exit.ql`、`178_sync_question_mark_drops_owned_locals.ql`、`179_sync_extern_enum_payload_drop.ql`、`tests/ui/drop_move_enum_payload{,_generic}.{ql,stderr}`。
- 临时值析构：丢弃点析构自 M6b 起按丢弃点落地（表达式语句、`let _ =`、块尾、match 臂尾、调用实参）。最后一个实测缺口「语句位**无 else** `if` 的 then 分支尾临时值」**已解决**（p2temp，`b8c5c15b`，2026-12-08）：`crates/ql-mir/src/lower.rs` 的 `block_tail_needs_per_branch_discard` 让 then 块自己的 scope exit 析构；回归 `ramdon_tests/executable_examples/180_sync_if_stmt_then_temp_drop.ql`（exit=42）与 `fixtures/codegen/pass/if_stmt_then_temp_drop.ql`。
- 重赋值先析构旧值（G7）：**已解决**（`f6ad76b6`，2026-12-07）：`emit_reassignment_old_value_drop`（`crates/ql-mir/src/lower.rs:3696`）在两处 Assign 降级点条件析构旧值；回归 `crates/ql-mir/tests/drop_lowering.rs` 六个用例、`fixtures/codegen/pass/reassign_drop_old_value.ql`、`ramdon_tests/executable_examples/120_sync_reassign_drops_old_value.ql`。**仍缺**：带 projection 的字段/数组元素重赋值（G7b，`target/m6design/probes/adhoc/g7b_*`）。
- 仍缺（未修，不在 P2a/P2b 范围）：字面量纪律（字面量在只读数据段）；`&T` 借用参数（实测 `&Int` 形参报 `expected identifier path segment`，`*const` 需 unsafe）；`drop` 类型复制诊断（`c03` `ql check` 过、`ql run` exit 1 且无诊断文本）。
- 状态：P2 的已解决项以上文 commit/回归为准；未解决项以可复现探针为准，确认缺口后按「编译器修复 + executable/IR/ui 三层回归」补。

### 4.2 B2 规范空隙的负例（uidiag，task-299）——**已交付**
- task-299 已交付：4 条 UI（operator missing impl / trait impl 签名不匹配 / extend 重复实例方法 / `?` 错误类型不匹配）+ 1 条 crates 侧跨包 Drop 工程测试（5 case）；分支提交 `5c824348`，其等价实现 `2be0dc83` **已在 base 祖先链上**（`git merge-base --is-ancestor 2be0dc83 HEAD` 成功）。
- 2026-12-08 追加：`df7a7fa9` 在 main 补 6 对 P2 负例（Drop 泛型参数/接收者非 `move self`/按名调析构、`?` 在不可失败函数、`?` 跨 fallible 枚举种类、extend 重复方法）。**base `bf28e6b9` 不含这 6 对**（base 为 52 对；main 加到 58 对后语料 882→888 尚未冻结，属 tools 写入范围）。
- 仍缺负例：跨包 Drop 的 `ql check` 负例（今天由 crates 侧工程测试覆盖，没有 `tests/ui` 夹具）。

### 4.3 IR 层覆盖（irfixtures，task-298，2026-12-08 复核）——**已解决**
- 136 个 IR golden（`tests/codegen/pass` 134 + `bare/pass` 2）**全部被 cargo 测试作为 IR 断言目标**，(b) 只引用不断言 0、(c) 完全未引用 0、缺同名 `.ql` 0；467 条 codegen 路径字面量全部在盘（审计报告说的悬空 `dynamic_task_handle.ql` **不成立**）；
- 无 `.ll` 的 119 个 `.ql` 属 build-only/运行用例（255 个 `.ql` − 136），不强行造 golden；
- 审计说的 8 个孤儿 golden / 4 条 `expected_exit: 0` 弱断言已在 main `309838a1`/`ef5e7088` 修完（base 的祖先），新增 `crates/ql-cli/tests/codegen_corpus_registry.rs` 4 个不变式守卫（`a203ba8f`，2026-12-08 已提交，main 上待 tester 绿）；
- 剩余真实弱项：部分 execute 型 golden 只校验构建成功（合法），运行时行为由 executable_examples 覆盖。

### 4.4 B1.5（bridge 拆除，DP1，5–8 人日）——**S1/S2 已完成，S3 进行中**
- **前提更正（b1bridge 实测 2026-12-08）**：代码里并没有"名字键控 bridge 注册表"（`string_builders`/`prelude_fn_sources`/`op_protocols`/`builtin_values` 全仓 0 命中，`ql-driver` 无 session/init）；真实的耦合是 `crates/ql-cli/src/dependency_bridge_direct.rs` 里两条近重复的 ~120 行安装序列（reporting/quiet），以及 build/run/test 与 check/analysis 三条启动路径各自调用；
- **S1/S2 已完成并合入 main**（`9414d273`，2026-12-08）：`bridge_system_call.rs` 新增 `SystemCall` 8 变体枚举（声明顺序单一来源）+ 统一 installer + 薄转发，`dependency_bridge_direct.rs` 3 个公开签名不变、body 变薄；design note `docs/plans/2026-12-08-b15-bridge-unify.md`（明确拒绝 `Box<dyn Any>` 运行期注册表，因 8 个 pass 输入输出类型各异）；
- **S3 进行中**：`BridgeInstallSink::extra_type_requirements`/`declaration_order` 两个 sink 输入与 `PACKAGE_UNDER_TEST_DECLARATION_ORDER` 已落（`a70168d4`，HEAD 祖先）；`collect_package_under_test_bridge_items` 仍自带一套 `required_types_by_module_path` 累积、未改「sink 渲染 + 安装器累积」（S3 剩余见 b15 doc §7）。S4（三入口收敛到 `BridgeInstallSite`）、S5（删过渡壳）、S6（全量回归）未开始。
- 正确性闸门：`crates/ql-cli/tests/project_cross_package_drop_diag.rs`。

### 4.5 已知工具缺陷（不在语言语义内，登记）
- `ql build` 失败残留 `<源名>.<纳秒>.codegen.ll/.obj`；
- `ql test` 不接受 `--link-arg`；
- `ql check .` 负例扫描口径（file-mode vs package-mode）与负例基线行数漂移；
- 构建非确定性：同源连续 rebuild 的 `main.exe`/`lib.lib` sha256 每次不同（`.qi` 稳定），疑似 codegen 临时名/调试信息进产物（2026-12-08 B37 实测）。

## 5. 测试体系与覆盖（当前，2026-12-08 冻结口径）

| 层 | 规模 | 判据/入口 |
|---|---|---|
| 前端 oracle 语料 | **882 文件**（860 `.ql` + 22 `.qi`）× 4 stage = **3528 用例**；T0 124 项 | `tools/frontend-diff.ps1`，逐字节；B38b 3528/3528 |
| cargo 集成测试（ql-cli） | **237 个 `.rs` 测试文件**（`crates/ql-cli/tests/` 递归盘面计数，2026-12-08） | `cargo test -p ql-cli`；全量基线见 tester B38 报告，本 worktree 未复跑（未实测） |
| UI 负例 | **52 对** `.ql`+`.stderr`（2026-12-08 base 盘面计数） | `tests/ui` 逐字节 |
| IR golden | 136 个 `.ll`（134 pass + 2 bare） | `crates/ql-cli/tests/codegen_*` |
| 可执行回归 | `executable_examples.rs` 登记 **161 条 `.ql` 路径**（`ramdon_tests/executable_examples` 目录同为 161 个 `.ql`；rg/Get-ChildItem 盘面计数，2026-12-08） | 退出码 + expected_exit（`executable_examples.rs`，0 ignore） |
| stdlib 冒烟 | **40 个** | `ql test stdlib`（B38b 40/40） |
| 自举前端测试 | **12 个** | `ql test selfhost/frontend`（B38b 12/12；`selfhost_stage_tests.rs` 钉住） |
| 平台/裸机 | QEMU thumbv7m、IOCP | `platform/`、`tests/codegen/bare` |

## 6. 下一步建议（顺序，2026-12-08 傍晚状态）

1. **已收口**：task-299（UI 负例，`2be0dc83` 等价已进 base）、task-301（stdlib 深测试，40/40）、task-298（IR 守卫，`a203ba8f`）、task-302（p2temp，`b8c5c15b`）——下一步是 tester 在 882 冻结口径上跑一遍全量回归并回填 §5。
2. P2 收尾：G7b（字段/数组元素重赋值旧值析构，M6a）；字面量纪律/`&T` 参数仍是缺口；`drop` 类型复制诊断（`c03`）。
3. B1.5：S3 余项（`collect_package_under_test_bridge_items` 改 sink）+ S4/S5/S6；之后用自举前端替换 Rust 前端做 stage2 差分（B2 起点）。
4. cargo 全量基线纳入日常门禁（当前无 CI，需本地脚本）；**本 worktree 零编译，cargo 数全部未实测**。

## 7. 事实边界

本文所有数字来自 tester 报告或仓库实测；`cargo test -p ql-cli` 全量基线的逐 target 计数（tester B38/B38b）未在本 worktree 复跑（零编译约束），只引用已提交的提交信息/README 记录；凡未复跑处均标「未实测」。
