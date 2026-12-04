# Stdlib Generics and Collections Roadmap

> 最后同步：2026-11-29。能力清单以 [当前支持基线](/roadmap/current-supported-surface) 为准；本页只保留 stdlib 的判断与剩余工作。

目标是让 `stdlib` 成为真实项目可消费的普通 Qlang workspace，而不是测试夹具。

## 已落地

- 包：`std.core`、`std.option`、`std.result`、`std.array`、`std.test`。
- generic carrier：`Option[T]`、`Result[T, E]`。
- `std.core` 聚合、布尔聚合、顺序判断和中位数只保留 canonical length-generic helpers：`sum_ints`、`product_ints`、`average_ints`、`max_ints`、`min_ints`、`median_ints`、`all_bools`、`any_bools`、`none_bools`、`is_ascending_ints`、`is_descending_ints`。
- `std.array` 有 canonical length-generic access/query/count/mismatch helpers、Int/Bool aggregate facade、`reverse_array[T, N]` 和 `repeat_array[T, N]`；Int/Bool aggregate facade 委托 `std.core` canonical aggregate helpers。
- `std.option` / `std.result` 只保留 generic carrier API；`IntOption` / `BoolOption` / `IntResult` / `BoolResult` 等 concrete carrier API 已删除。
- 数组长度泛型参数可作为 `Int` 值读取。
- 重复数组字面量 `[value; N]` 支持整数字面量长度和数组长度泛型。
- dependency generic bridge 支持 wrapper specialization 内继续直调同模块 generic helper，也支持 dependency generic body 内调用直接依赖导入的 generic helper。
- dependency generic bridge 可从外层调用参数/返回上下文推断嵌套 direct-call specialization。
- 单文件和 project 入口共用本地 generic free function direct-call specialization。
- package-local smoke 的状态聚合已使用 length-generic 数组 helper，不再保留 `sum4` / `sum6` 这类测试内固定 arity helper，也不再用 `0` padding 凑固定长度。
- `ql project init --stdlib` 已生成可 `check/run/test` 的模板。

## 事实核对（2026-11-29）

实跑可确认：

- `ql project targets stdlib` 列出 5 个包，每个包一个 `lib: src/lib.ql`。
- `ql check --sync-interfaces stdlib` 通过，exit 0，并逐包输出 `ok interface`。
- 6 个 `.qi` 已提交进 git：5 个包各一个，加 `stdlib/examples/starter/stdlib.starter.qi`。
- `ql project init --stdlib <stdlib 路径>` 生成 `qlang.toml`、`src/lib.ql`、`src/main.ql`、`tests/smoke.ql`。生成后 `check` / `run` / `test` 都能走通。
- `ql test stdlib` 是 6 passed / 0 failed（2026-11-29 修好；此前失败的真因是静态库链接顺序）。
- 标准库用本地路径依赖消费，不是 prelude。
- `std.test` 已在 2026-11-30 收敛成 6 个断言：`assert_eq` / `assert_ne` / `assert_some` / `assert_none` / `assert_ok` / `assert_err`（`stdlib/packages/test/src/lib.ql` 53 行）。旧的 83 个 `expect_*` 转发函数与 54 行逐一重导出全部删除；`merge_statuses` 删除（与 `std.core.sum_ints` 逐字相同）。
- `assert_eq` / `assert_ne` 现在对标量与聚合都可靠：数组与 enum 的 `==` 在 **2026-12-04** 起按结构比较（此前在 codegen 被拒，报 `LLVM IR backend foundation only supports integer, float, bool, or string equality comparisons`），数组断言不必再逐元素写。

已从实现移除的 API 不要当现状写：`first3_array` / `reverse3_array` / `repeat3_array`、`sum3_int` / `max4_int` / `median3_int` / `all5_bool` / `is_ascending4_int`、`expect_*3/4/5`、`merge_status3/4/5/6`、以及全部 `expect_*`（2026-11-30 起改成 `assert_*`）。全仓库已无引用。

## 事实核对后的剩余工作

- generic monomorphization 与 dependency-aware backend 仍缺。codegen 对泛型函数直接拒绝：`LLVM IR backend foundation does not support generic functions yet`（`crates/ql-codegen-llvm/src/emitter.rs:885`）。
- method generic 与 value generic import 仍未做。
- `ql test stdlib` 的 1 个失败要先修掉。

## 下一步顺序

1. 继续修 generic monomorphization 和 dependency-aware backend，让测试和真实项目能直接消费 generic public functions。
2. 为每个 public stdlib API 补 package-local 测试和 downstream consumer smoke。
3. 扩 method/value generic import 和非 direct-call generic 值前，先补清楚 monomorphization contract。

## 规则

- 不新增 `foo3/foo4/foo5` API；先补语言能力，再用 canonical generic API 表达。
- 不把测试 helper 当作标准库 API；测试内聚合也不得新增固定 arity helper。
- 不把 variadic 写进 stdlib 文档，直到语言语法和后端都落地。
- 实现未通过 downstream `ql check/build/run/test` 前，不宣称可用。

## 验证

```powershell
cargo run -q -p ql-cli -- project targets stdlib
cargo run -q -p ql-cli -- check --sync-interfaces stdlib
cargo run -q -p ql-cli -- test stdlib
```
