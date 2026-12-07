# RFC 001：析构机制（M6）

> 状态：实施中。M6a（泛型 Drop / 枚举 glue / `DropPlace`）、M6b1（丢弃临时值析构）已落地；
> M6b2（临时值 drop flag 注册）与 M6c（stdlib 所有权硬化）见排期。
>
> 权威设计：`docs/design/destructor-mechanism.md`。本 RFC 只固定**跨切片不变量**：哪些值必须析构、
> 在哪个点析构、哪些形状暂时不保证。文中「实测」都指 2026-12-07 在 `ad318e5e` 基线与 M6b1 分支
> （`m6b1-discard-drops`）上的真实运行结果，命令与退出码见 `target/m6b1/report.md`。

## 1. 契约摘要

Qlang 是「显式所有权 + 编译期析构」的语言：一个值的所有权被丢弃时，它的 `Drop` 必须在丢弃点
运行**恰好一次**。M6 之前，只有「绑定离开作用域」「重赋值旧值」「函数返回/早退」这几条路径会析构；
「算了结果但没用」的值（表达式语句、`let _`、语句位置的 `if`/块表达式）会被静默跳过——既不析构，
也不报错，是纯泄漏。M6b1 把这一类路径补齐。

## 4. 语义定义

### 4.1 丢弃点与 `_` 的语义差异（2026-12-07 实测）

**`_` 不是绑定，是丢弃点。** Qlang 的 `let _ = value;` 是 **move-and-drop**：`value` 被移动进一个
匿名位置，并在该 `let` 语句结束时立即析构。

- 与 Rust 的差异：Rust 的 `_` 模式既不 move 也不析构（`let _ = x;` 不会让 `x` 失效），Qlang 选择
  「`_` = 立即丢弃」，因此 `let _ = file;` 之后 `file` 不可再用。这条语义由 borrowck 现有实现
  固化（move 后使用报 `local ... was used after move`），不是 M6b1 新引入的。
- 只在 `let` 语句位置成立：`match` / `for` / 元组解构模式里的 `_` 是「这个位置不绑定」，值仍归
  来源（容器、迭代器、被匹配的值）所有，**不是**丢弃点。M6b1 因此只改 `lower_stmt` 的 `Let`
  分支，没有把析构塞进共用的 `emit_pattern_binding`（它有 `let`/`for`/两个 `match` 臂四个调用点，
  在共用函数里加析构会让 `for` 的 item 与 pattern binding 双登记——见 §6.3 与 M6c 安全闸 G2）。
- 语句位置的裸局部名（`a;`）不是丢弃点：它是 place 读，绑定自己的作用域析构负责它。
- 语句位置的 `if` / 块表达式：两支持续类型必须一致（或一支发散）才处置，取分支尾表达式真实类型
  在汇合点析构一次。

**丢弃点清单（M6b1 实现后必须成立）**

| 形状 | 例子 | 语义 |
| --- | --- | --- |
| 表达式语句的调用返回值 | `make();` | 返回值当场析构一次 |
| `let _ = <值>` | `let _ = file;` | move-and-drop，来源在 move 点清 drop flag，丢弃点析构一次 |
| 语句位置的 `if` / 块表达式 | `if c { make() } else { make() };` | 汇合点析构一次 |
| 聚合体/元组/数组构造被丢弃 | `Box2 { item: leaf };` | 逐字段析构（实测 `exit 1234`） |
| 循环体内的语句丢弃 | `while ... { make(); }` | 每轮一次 |

**安全闸（保守排除，宁泄漏不双析构）**：只有能证明「值在本处求值新建、所有权没有旁路」才插析构。
方法调用返回值（接收者方式只说明 `self` 怎么传，不说明方法返回的是转移还是按位复制）、`extern "c"`
声明返回值、`__ql_bridge_` 泛型特化函数返回值、投影/`&x`/`match`/`?`/闭包调用一律不处置。
典型排除：`View.at(&self) -> Option[T]` 返回的是容器仍持有的元素的按位复制；`Vec.pop(var self)`
返回移出元素。跨包方法体在调用方不可见，编译器在丢弃点分辨不出复制还是转移。

## 6. 时序与实现约束

### 6.3 析构时序与 caveat

1. **丢弃点的析构是「立刻」的**：与作用域析构不同，`DropPlace` 不带 drop flag，也不注册
   scope cleanup；M6b1 只用它，不改 `CleanupKind` 体系、不改 codegen。因此同一形状不会在
   作用域退出时再析构一次。
2. **来源的 flag 必须先清**：`let _ = file;` 的语义依赖 `emit_move_clears` 在 move 点清掉
   `file` 的 flag；否则「丢弃点 + 作用域退出」= 双析构。MIR 单测 `let_underscore_moves_the_
   binding_and_drops_it_once` 钉住这一点。
3. **聚合构造的操作数所有权**：结构体/元组/数组字面量构造被丢弃时，字段操作数的 flag 由
   `lower_expr_to_operand`/构造路径负责清（M6a 的 drop-elaboration 前提），M6b1 只负责在丢弃点
   触发字段析构。若以后构造路径改成「拷贝语义」，这里要先改。
4. **暂时不覆盖**：`for` 消费语义（iterable/item）、返回位置的枚举构造（`Option.Some(local)` 在
   依赖泛型体里 `Ty::Import` 的 `needs_drop` 恒 false，来源 flag 不清）、方法交回值、返回/形参/
   回调交回的值、泛型临时值的 drop flag 注册。这些是 M6b-2 / M6c 的范围；M6b1 在它们之前落地
   不会扩面（`target/m6c` 的 P1–P10 探针与基线逐项一致）。
5. **`let _ = go f();` 不是丢弃点**：typeck 明确诊断拒绝（task handle 必须绑给 `go f();` 语句，
   不能丢弃）。
6. **跨包方法的分辨**：bridge 把依赖源码复制进消费者包做泛型特化，本地函数与跨包函数在丢弃点
   形状不可区分；安全闸按 `__ql_bridge_` 前缀与 `extern "c"` 声明排除。前缀是 bridge 实现细节
   （`crates/ql-cli/src/dependency_bridge_names.rs`），改名时 MIR 单测会红，提醒重核。

## 7. 验收（可直接执行）

- MIR 单测：`cargo test -p ql-mir --test discarded_value_drop`（10 项）。
- IR 金样：`cargo test -p ql-cli --test codegen_discarded_value_drop_ir`（3 项）。
- 可执行例子：`ramdon_tests/executable_examples/138/139/140`，登记在
  `crates/ql-cli/tests/executable_examples.rs`。
- 包模式（bridge + 泛型 + std 依赖）：`examples/discard-report`，
  `cargo test -p ql-cli --test project_run_examples_discard_report`。
- 回归：`ql test stdlib`（29/0）、`ql check .`（error 数 89，与基线一致）。
