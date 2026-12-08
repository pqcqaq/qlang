# B1.5 桥接统一（design note）

任务 task-300。工作树 `F:\qlang-wt\b1bridge`（分支 `b1bridge`，基线 `eb40dab5`）。本文只描述目标形态与分片，不含实现细节之外的语义变更；所有分片以「桥接输出逐字节不变」为闸门。

## 0. 前提核对（任务描述与代码现状的三处偏差）

| 任务描述 | 代码现状 |
| --- | --- |
| bridge 注册表 / session 初始化在 `crates/ql-driver/src/` | 该目录只有 `atomic_write.rs` / `build.rs` / `ffi.rs` / `lib.rs` / `platform.rs` / `toolchain.rs`，**没有 bridge 注册表、没有 session/init**；全仓 grep `SystemCall` 零命中 |
| 名字键控 per-feature 注册表（`string_builders` / `prelude_fn_sources` / `op_protocols` / `builtin_values`） | 全仓不存在这些符号；`RuntimeHook`（`crates/ql-codegen-llvm/src/legacy_hooks.rs`）是已退休的 async hook 词汇，与 bridge 无关 |
| main / CLI / test 三条启动路径 | 真正的桥接入口在 `crates/ql-cli/src/dependency_bridge_direct.rs`（`dependency_bridge_*.rs` 共 40+ 文件）。调用方三条：**build/run**（`project_target_build_prep.rs:131` reporting、`:247`/`:265` quiet）、**test**（同前 + `dependency_bridge_package_under_test.rs:21`）、**check**（`check_files_context.rs:73`、`cli_analysis.rs:93` quiet） |

因此"删掉按名字查找的注册表"在本仓无删除对象。真正脆弱的是：**同一条桥接序列被手写两遍**——
`render_direct_dependency_bridge_items_with_requirements`（reporting，`Result<_, u8>`）与
`render_direct_dependency_bridge_items_quiet`（quiet，`Result<_, PrepareProjectTargetBuildError>`）各约 120 行，
8 个 feature 的计算顺序、`required_types_by_module_path` 累积链、声明拼接顺序都必须逐行同步；漏一处就得到
"能编译但门面不同"的桥接。B1.5 的统一对象定为这条序列。

## 1. 目标形态

- `SystemCall`（新 `crates/ql-cli/src/bridge_system_call.rs`）：桥接 8 个安装期 feature 的单枚举；
  `SystemCall::ALL` 是**声明拼接顺序**的单一来源（renderer 按 feature 查找，拼接顺序不可能与渲染脱节）。
- `BridgeInstallSink`（同文件）：8 个 feature 各一个方法的 trait，`type Error` 区分 reporting（`u8`）与
  quiet（`PrepareProjectTargetBuildError`）。现有 8 组 `render_*` / `render_*_quiet` 函数**本体不动**，
  由 sink 实现做薄转发。
- `install_direct_dependency_bridge(sink, manifest_path, source, extra_type_requirements)`：唯一 install 入口，
  序列只写一次；`extra_type_requirements` 用 `Option` 表达"reporting 才预置"的差异（quiet 传 `None`）。
- 过渡壳：`render_direct_dependency_bridge_items{,_with_requirements,_quiet}` 三个公开函数保留且签名不变
  ⇒ S1–S2 期间三条启动路径零改动。
- 明确**不**用名字键控动态注册表：8 个 feature 的输入/输出类型互不相同，`Box<dyn Any>` 式注册把类型错误
  从编译期挪到运行期，与"行为保持"相悖。`SystemCall` 枚举 + trait 即本仓的"单枚举 + 一次性安装"。

## 2. 分片顺序与每片不变量

| 片 | 内容 | 不变量 |
| --- | --- | --- |
| S1 | 新增 `bridge_system_call.rs`（`SystemCall`+`ALL`+`BridgeInstallSink`+`install_direct_dependency_bridge`+顺序拼接助手）+ `main.rs` 加 `mod` | 纯新增、无调用方改动；编译产物行为 0 变化 |
| S2 | `dependency_bridge_direct.rs` 两个大函数改为「构造 sink → 转发统一入口」，删除重复序列 | 桥接输出逐字节不变：8 个 feature 顺序、累积链、`extra_type_requirements` 注入点（values 之后、functions 类型合并之前）、拼接顺序、`source_rewrites` 组成全部照抄 |
| S3 | package-under-test 桥接（`dependency_bridge_package_under_test.rs` + collection）共用同一 sink/入口（task-303 落地范围见 §6） | test 路径输出不变；消除第三套 required-types 收集 |
| S4 ✅ | 启动期一次性安装：三条路径在 prep 层各解析一次、把结果向下传递，直接调用收敛到一个 `BridgeInstallSite` 记录点 | 调用点变更但每次编译单元仍只解析一次；无名字键控 |
| S5 | 删过渡壳（三个公开函数），sink selection 由启动路径显式给出 | 三路径行为不变；`.qi` / 接口面不变 |
| S6 | 回归与收口（见 §4） | 全绿后关闭 task-300 |

**状态（2026-12-08 傍晚，main `bf28e6b9`；本节数字均以 base 盘面实测为准）**
- **S1 / S2：已完成并合入 main**。`9414d273` 是 base 祖先（`git merge-base --is-ancestor 9414d273 HEAD` 成功），`crates/ql-cli/src/bridge_system_call.rs`（273 行，`SystemCall` 8 变体 + `BridgeInstallSink` + `install_direct_dependency_bridge`）在树内，`dependency_bridge_direct.rs` 的两个公开入口已变薄转发。
- **S3：进行中**。sink 的两个输入已落地（`a70168d4`：`BridgeInstallSink::extra_type_requirements`/`declaration_order`、`join_system_call_sections`、`PACKAGE_UNDER_TEST_DECLARATION_ORDER`，均在 `bridge_system_call.rs`）；但 `collect_package_under_test_bridge_items` 至今仍自带 required-types 累积，尚未改成「sink 渲染 + 安装器累积」（详见 §7 的「未落地」项）。
- **S4：已完成（2026-12-08，分支 `b15s4`，base `5fbd1263`）**。`BridgeInstallSite` /
  `BridgeInstallEdition` 落在 `bridge_system_call.rs`；`dependency_bridge_direct.rs`
  三个过渡壳与 package-under-test 安装入口都改为「构造 sink + site → `install()`」，
  安装引擎成为该模块私有。详见 §8。
- **S5 / S6：已完成（2026-12-08，task-322，main `5122b77e`）**：S5 删除 3 个过渡壳、5 个调用点内联 `BridgeInstallSite`（edition 映射不变：build/run/test→Reporting，check/analysis→Quiet）；S6 全量回归由 tester B45 签收（`--bin ql` 409/409、bridge 三 target、stdlib 40、selfhost 12、T0 124/124、check-baseline 五项、executable 170）。详见 §9。

## 3. 全片不变量

- 桥接输出（`declarations` 文本、`source_rewrites` 顺序）逐字节不变；`.qi` 格式不动。
- 错误语义不变：reporting 仍 `Result<_, u8>`，quiet 仍 `Result<_, PrepareProjectTargetBuildError>`。
- 不改 main、不清理磁盘、LF 行尾；不动 `QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION` 开关语义。
- 新增 feature 的成本从"两处 120 行序列各改一次"降为"1 个 enum 变体 + 1 个 trait 方法 + 2 个 sink 实现一行 + 1 个拼接项"。

## 4. 验收（tester 执行）

1. `cargo fmt --all --check`
2. `cargo test -p ql-cli`（新单测：`bridge_system_call::tests::every_feature_is_joined_once_in_canonical_order`；原有 `dependency_bridge_direct_tests` 经过渡壳仍应通过）
3. `cargo build -p ql-cli` 后 `target\debug\ql.exe test stdlib`（基线 32/32）、`ql test selfhost/frontend`（基线 12/12）
4. 行为对照：`ql run ramdon_tests/executable_examples/178_cross_package_discarded_owning_method`（`expected_exit=1`）、`ql run examples/discard-report`（基线 `ql check` exit 0、`ql run` exit 10）
5. 跨包回归：任一 `use` 依赖的样例 `ql build` 生成的替换源码与基线逐字节 diff（重点看 declarations 段顺序）

## 5. 风险

- S2 的唯一风险是"抄漏一处顺序/累积点"——本片通过把序列集中到一处而非重写语义来规避；tester 的第 3–5 项即为此闸门。
- 8 个 renderer 的内部语义（B0 期桥接）不在本任务范围；S3–S5 只搬调用方式，不改渲染内容。
- 无法本地编译验证（subagent 零编译约束），故 S1–S2 按"可编译优先"的保守写法落地，全部类型来自现有函数签名，未引入 trait object、泛型关联类型之外的任何运行期分发。

## 6. 跨包同名规则（task-305，`f1bridge` 分支补充）

触发回归：`crates/ql-cli/tests/project_test_same_name_sibling_reexport.rs::test_package_test_recovers_same_name_dependency_reexport_across_packages`（f1recur 6f1e5812 新增用例，parent `eb40dab5` 即红，非 b1bridge 引入）。工程形状：`app/src/lib.ql` 定义 `pub fn same_name`，并以 `use dep.same_name as dep_same_name` 导入依赖包同名 `pub fn`。`ql test` / `ql build` 在合成 direct dependency public function bridge 时报 `dependency-function-local-conflict`；`ql check` 通过（check 不合成 direct dependency bridge）。

根因：`crates/ql-cli/src/dependency_bridge_public_function_forwarders.rs` 的 non-generic 分支在 09c8e263「switch bridge key to consumer local name」之后仍保留了更早的 `occupied_root_names.contains(&function.name)` 预检。该预检对应旧实现（桥接固定声明 `const <exporting symbol>`）的语义。现实现只声明：

- `extern "c" fn __ql_bridge_<module path>_<symbol>`（module-qualified，永远唯一）；加
- 每个 **consumer 本地名**一条 `const <local_name>: <callable type> = <export name>`。

因此 exporting symbol 名本身不再是 root 模块声明名；真正会与 root 顶层定义冲突的是 local name 集合（`dependency_import_local_names_for_module_function` 的结果）。旧预检把「root 有同名顶层项」一律判死，误伤了「root 定义 `same_name` + 依赖同名函数以别名导入」这一合法形状。

解决规则（最小且不改变语义）：

1. 删除按 `function.name` 的预检；冲突判定只对**实际渲染的 local name** 做（即 `local_names` 循环里已有的 `occupied_root_names.contains(local_name)`），报同样的 `dependency-function-local-conflict`。
2. 语义边界：
   - root 定义 `same_name`、依赖同名函数以 `as dep_same_name` 导入 ⇒ 合法；桥接渲染 `const dep_same_name`，调用各自解析到 root 定义 / 依赖包符号。
   - root 定义 `same_name` 且 `use dep.same_name`（不加别名），或该依赖函数被下游按值引用（`required_by_value` 回退把 exporting name 加入 local names）⇒ 仍报 `dependency-function-local-conflict`（桥接确实要声明同名 `const`），不静默跳过桥。
3. 单测同步：`module_function_forwarders_report_local_conflicts` 的 root source 改为带 `use dep.add`（未别名），让冲突来源与修复后的判定点一致；新增 `module_function_forwarders_allow_root_definition_shadowing_the_exporting_name` 钉住正例。项目级正例：`test_package_test_keeps_local_and_dependency_same_name_apart`。错误契约测试 `project_build_dependency_conflict_contracts::build_package_path_json_reports_dependency_public_function_local_conflict` 的工程 shape 由 `use dep.add as sum` 改为未别名 `use dep.add`：`as sum` 形状按新规则合法（不再报错），冲突改由真正绑定 local name `add` 的未别名导入触发，`dependency-function-local-conflict` 契约与 message 不变。

未覆盖：generic specialization 分支有自己的 qualified-key 判定，本修复不动；`ql check` 本就不合成 direct dependency bridge，其行为不受影响。
## 7. S3 进度（task-303：分支 `b1bridge2`，base `66d9f135`）

- 已落地：
  - `BridgeInstallSink` 新增两个 **sink 输入**，`install_direct_dependency_bridge` 不再收
    `extra_type_requirements` 参数：`extra_type_requirements`（package-under-test 镜像声明的
    字段类型 / Drop 需求，默认空）与 `declaration_order`（该单元的声明拼接顺序，默认
    `SystemCall::ALL`）。依赖桥 reporting sink 携带调用方需求，三个公开过渡壳签名不变。
  - 第三套安装点的声明拼接改为共用 `join_system_call_sections`；顺序由
    `PACKAGE_UNDER_TEST_DECLARATION_ORDER`（类型 → 函数 → 方法 → extend → drop）这一处
    `SystemCall` 数据给出，test 路径字节输出不变。
- 未落地（需下一片）：`collect_package_under_test_bridge_items` 仍自带一套
  `required_types_by_module_path` 累积，尚未改成「sink 渲染 + 安装器累积」。这需要把
  collection 的 5 组 out-param 收集器改写为 sink 方法，并同步改写
  `dependency_bridge_package_under_test_collection_tests.rs`（289 行断言按细分 Vec 段写，
  零编译约束下不宜与本片的 sink 输入改动同批落地）。S4（build/run/test 与
  check/analysis 三入口收敛到 `BridgeInstallSite`）未开始。
- 复现结论（探针 `target\b1bridge2\probe\`）：在 prebuilt `F:\qlang-patches\tester\ql.exe`
  上，消费者 `impl Drop for dep.Resource` 的拒绝诊断、跨包 struct 字段持有 Drop 依赖类型、
  package-under-test 单文件与兄弟模块嵌套字段的 Drop 转发均已按预期工作；因此 S3 是
  结构性统一（消除第三套累积/拼接），不是在旧编译器上可复现的失败行为修复。
  `crates/ql-cli/tests/project_cross_package_drop_diag.rs` 是上述两处改动的回归闸门。

## 8. S4 进度（task-320：分支 `b15s4`，base `5fbd1263`）

- 已落地：
  - `crates/ql-cli/src/bridge_system_call.rs` 新增 `BridgeInstallEdition`
    （`Reporting` / `Quiet` / `PackageUnderTest`）与 `BridgeInstallSite<'a, S>`：
    site 记录本启动路径的 edition、声明拼接顺序（由 edition 派生：依赖桥
    `SystemCall::ALL`，包测试桥 `PACKAGE_UNDER_TEST_DECLARATION_ORDER`）、被安装
    单元的 `manifest_path` / `source`（只借用，不解析、不缓存）以及 sink。
    `install()` 是安装序列的唯一对外入口；安装引擎改为模块私有
    `install_direct_dependency_bridge_in_order(sink, declaration_order, ...)`。
  - `dependency_bridge_direct.rs` 三个过渡壳（reporting / reporting+requirements /
    quiet）不再直接调用安装引擎，各构造一次 site 并 `install()`；S5 仍会删掉它们。
  - `dependency_bridge_package_under_test_install.rs` 的安装入口同样走
    `BridgeInstallSite::new(..., BridgeInstallEdition::PackageUnderTest, ...)`。
  - 三个启动路径的*调用点*未变（build/run 与 test 的 prep、check/analysis 的
    `check_files_context` / `cli_analysis` 仍经过渡壳），入口差异只落在 site 的
    edition/sink/顺序上；每单元仍只安装一次（site 不重解析单元）。
  - 单测：`bridge_system_call::tests` 原 3 个 installer 用例改走 site，并新增
    `site_edition_decides_the_declaration_order_it_installs`、
    `quiet_and_reporting_sites_install_identical_declarations` 两个不变量用例。
- 行为等价论证：site 只把原先 `install_direct_dependency_bridge(&sink, ...)` 的参数
  原样转交（sink 同、manifest/source 同、join 用同一个
  `join_system_call_sections`）；声明顺序仍由 `SystemCall` 数据给出，且 site 与
  sink 的顺序在 `install()` 里 `debug_assert` 一致；`source_rewrites` 组成逻辑未动。
  因此三个 edition 的字节输出不变。
- **S5 已完成**（`5122b77e`）：三个公开过渡函数已删除，`dependency_bridge_direct.rs` 只剩 `ReportingBridgeSink`/`QuietBridgeSink` 两个数据（新增 `new`/`with_requirements` 构造器），无安装入口；5 个生产调用点（`project_target_build_prep.rs` ×3、`check_files_context.rs`、`cli_analysis.rs`）直接构造 sink + site。静态度量：`render_direct_dependency_bridge_items` 0 命中、rustfmt `--edition 2024` 7 文件 diff=0、clippy 相对 base 112w/0e 不变；行为闸门见 §9。
- 未做（S3 遗留，仍待下一片）：`collect_package_under_test_bridge_items` 的
  required-types 累积改写（见 §7「未落地」），S4 不触碰。


## 9. S5/S6 验收（tester B45，main `5122b77e`，2026-12-08 夜）

- 构建：`cargo build -p ql-cli` EXIT0；`ql build selfhost/frontend` EXIT0（main.exe 3,439,221B）。
- 回归：`--bin ql` **409/409**（同 commit 干净 worktree；主树因锁路径不可写而 408/1 环境假红）；`project_test_dependency_bridge` 21/21、`project_test_current_package_bridge` 13/13、`project_cross_package_drop_diag` 2/2（worktree；主树 1/2 环境假红）、`ui` 1/1；`ql test stdlib` 40/40；`ql test selfhost/frontend` 12/12。
- 前端：`frontend-diff -Tier T0 -Stage all` **124/124** diff 0。
- 基线：干净 worktree `check-baseline` 338/432/94/24/1 OK；`executable_examples` 4/4（170 例，112.2s，TMP 用普通目录）。
- fmt/clippy：7 个改动文件 rustfmt `--edition 2024` diff=0（顺带把 base 的非规范格式清掉）；仓库级 fmt 无新增漂移；clippy 相对 base 0 新增。
- 环境口径（与 B44 §7 一致）：主树 `target\debug\ql.exe` 的锁/临时目录写入受 capability 限制，bin-ql 与 crossdrop 的主树红为环境假红；同 commit 干净 worktree 为权威。