# 泛型 `impl` 的单态化（`impl[T] X[T]` → 方法能用）

> 状态：设计 + 实测报告，**未改编译器**。落盘时间 2026-12-01。
> 除标注「未实测」的条目外，本文每一条结论都有探针文件与实跑退出码。
> 探针目录：`<repo>/target/mono-audit/probe/`，二进制：`<repo>/target/mono-audit/debug/ql.exe`（`cargo build -p ql-cli`，`CARGO_TARGET_DIR=<repo>/target/mono-audit`）。

本文回答一个问题：**要让 `vec.push(x)`、`vec.len()` 这种「泛型类型上的方法」成为语言能力而不是自由函数加 `witness: *mut T` 形参，编译器必须在哪里、长出一个什么东西。**

结论一句话：**在 `ql-mir` 与 `ql-codegen-llvm` 之间加一个按「(泛型项, 具体类型实参)」为键的 MIR 单态化 pass，产出带类型实参的 body 与带类型实参后缀的符号；按 LLVM 签名去重后再发射。** 理由是：类型实参今天已经跟着 `Ty::Item { item_id, args }` 一路走到 codegen，只差「body 没有实例化键」这一步；而现有 textual specialization 是**解析前的源文本改写**，它只能把**泛型自由函数**按调用点复制成文本（方法本身永远不是它的特化源），且靠自带的字符串推断推类型——`Vec[T]` 这种「类型实参是泛型结构体」的调用它推不出来（第 3 节有 IR 证据）。

---

## 0. 术语

| 词 | 含义 |
| --- | --- |
| 泛型项 | 带 `generics` 的 `struct`/`enum`/`type`/`fn`，以及 `impl`/`extend` 块本身 |
| 实例化（instantiation） | 一个泛型项 + 一组具体类型实参，例如 `(Vec.push, [Int])` |
| 擦除位置（erased position） | `T` 只出现在指针后面（`*mut T`、`*const T`）时，LLVM 层不需要知道 `T` 是谁 |
| 布局相关位置 | `T` 作为字段直达、`[T; N]` 元素、非指针形参/返回，此时 LLVM 类型随实例化变化 |
| ABI 签名 | 形参/返回的 LLVM 类型串，例如 `({ ptr, i64, i64 }) -> i64` |

---

## 1. 实测基线：今天到底什么能用

### 1.1 意外可用：接收者布局与 `T` 无关时，泛型 `impl` 方法**今天就能端到端跑**

| 形态 | check | build | run | 探针 |
| --- | --- | --- | --- | --- |
| `struct Vec[T] { store: *mut T, length: Int, capacity: Int }` + `impl[T] Vec[T] { pub fn len(self) -> Int { return self.length } }` + `v.len()` | ok | ok（当年符号 `@ql_1_len`；2026-12-02 复核已变成 `define i64 @ql_m_1_len__inst_Int({ ptr, i64, i64 } %arg0)`——符号带模块与实例化键，见 `crates/ql-codegen-llvm/src/naming.rs:541-564`） | **0** | `vec_method_wanted.ql`、`vec_len_ok.ql` |
| 同上但 `Vec[Bool]` | ok | ok | **5** | `layout_invariant_only_bool.ql` |
| `struct Wrap[T] { tag: Int }` + `impl[T] Wrap[T] { pub fn tag_of(self) -> Int }` | ok | ok | **5** | `generic_impl_none_of_T_field.ql` |
| `struct Ref[T] { p: *mut T }` + `impl[T] Ref[T] { pub fn is_null(self) -> Bool }` + `-> *mut T` | ok | ok | **0/4** | `generic_impl_T_under_ptr_only.ql`、`generic_impl_ptr_T_called.ql` |
| `impl[T] Vec[T] { pub fn put(var self, value: *mut T) }` + `v.put(none)` | ok | ok（当年符号 `@ql_1_put`；2026-12-02 复核：同形态探针 `pub fn put(var self, value: *mut T) -> Int` 现在是 `define i64 @ql_put_1_put__inst_Int(ptr %arg0, ptr %arg1)`） | **1** | `erasure_ptr_T_param.ql` |
| `struct Wrap[T] { inner: Inner }`（`T` 不出现在字段里）| ok | ok | **3** | `layout_variant_under_nested_struct.ql` |
| `impl[T] Vec[T] { pub fn len; pub fn cap }` 两者都调 | ok | ok | **11** | `impl_generic_return_ok_concrete.ql` |

**规则（实测归纳，不是设计决定）**：泛型 `impl` 方法能被 emit，当且仅当**接收者布局不依赖 `T` 的具体身份**——`T` 只出现在 `*mut T` 后面，或干脆不出现。`*mut T` 在 ABI 层就是 `ptr`，`lower_llvm_type` 对 `Ty::Pointer` 直接给 `ptr`（`crates/ql-codegen-llvm/src/abi.rs:68` 的 `Ty::Pointer { .. } => Ok("ptr".to_owned())`），所以 `T` 根本不需要被知道。

反例（同一机制的另一面，全部 `does not support receiver parameter type `T` yet`）：

| 形态 | 探针 | 关键字 |
| --- | --- | --- |
| `struct Box2[T] { value: T }` + `impl[T] Box2[T] { pub fn nope(self) -> Int }` | `box_T_field_int_method.ql` | 字段直达 `T` |
| `struct Pair[T] { a: T, b: Int }` + `impl[T] Pair[T] { pub fn tag(self) -> Int }` | `layout_variant_two_fields.ql` | 同上 |
| `struct Pair[T] { a: T, b: T }` + 同一 impl 服务 `Pair[Int]`/`Pair[Bool]` | `abi_collision_two_layouts.ql` | 同上 + 两个布局 |
| `struct Buf[T] { store: [T; 4] }` + `pub fn first(self) -> T` | `generic_impl_array_of_T_called.ql` | `[T; N]` 不是擦除位置 |
| `impl[T] Pair[T] { pub fn ignore(self) -> Int { let x: T = self.first; } }` | `generic_impl_T_local.ql` | owning local 的声明类型是 `T` |
| `impl[K] Map[K, Int] { pub fn kindex(self) -> Int }` | `impl_two_params_partial.ql` | 部分实例化的接收者 |

### 1.2 「定义不用」与「调用才炸」：现在的失败点在发射端，不在定义端

| 形态 | check | build | run |
| --- | --- | --- |
| `impl[T] Pair[T] { pub fn first_of(self) -> T }`，**从不调用**（`main` 返回 0） | ok | ok（写出 .ll） | **0** |
| 同上但 `p.first_of()`（`p: Pair[Int]`）| ok | error `does not support receiver parameter type T` + `does not support return type T` | — |
| `impl[T] Vec[T] { pub fn push(var self, value: T) }`，**从不调用** | ok | ok | **0**，但 IR 里**没有 `push`**（既无 define 也无 declare） |
| 同上 + `v.push(5)` | ok | error `:3:25: does not support parameter type `T` yet` | — |
| 泛型 impl 方法只在**一个没人调的私有函数**里被调（`fn unused() { ... p.first_of() }`，`main` 不调它）| ok | **run exit 0** | `reach_unused_generic_method.ql` |

最后一行是关键：**「可发射」= 「被 `collect_reachable_functions` 从 `main` 走到的调用」**。**发射端**的拒绝因此能在「方法存在但没人调」的探针上完全隐身。本文所有「能用」的表项都确认过 `main` 真的走到了那个方法；凡没走到的，一律标出来（第 6 节那个 `drop_generic_with_trait.ql` 就是这种）。

三条独立机制叠在一起造成这个现象：

1. `receiver_param_type`（`crates/ql-codegen-llvm/src/naming.rs:696-714`）返回 `lower_type(impl_block.target)`，**没有做 `generic_type_substitutions`**。`impl[T] Vec[T]` 的目标类型因此是 `Ty::Item{Vec, args: [Ty::Generic("T")]}`——而 `struct_field_lowerings`（`crates/ql-codegen-llvm/src/emitter.rs:8586-8631`）会把这个 `T` 替换成 `T`（恒等替换），于是 `lower_llvm_type` 只在**字段类型本体是 `T`** 时撞上 `Ty::Generic`。这就是 1.1 与 1.1 反例的分界线。**这是三层里真正的阻塞源**（2026-12-01 复核）。
2. 与之耦合的第二条：codegen 从 typeck 重读局部量的类型（见 4.1），于是即使签名被实例化替换，body 内部 `seed_local_types` 拿到的仍是 `Ty::Generic("T")`，还得再过一次 `specialize_ty`。
3. 方法**自己的** `generics`（`impl Counter { pub fn add[U](self, x: U) }`）走 `library_function_refs` 的 `method.generics.is_empty()` 过滤，因此被静默丢弃；显式调用它是 `does not support generic functions yet`（探针 `method_generic_in_plain_impl.ql`）。**注意这条过滤不是 `impl[T]` 方法「定义不用」的原因**：impl 块的泛型在 impl 块上，`impl[T]` 的方法自身 `generics` 本来就是空的，所以它们一直都被枚举成 reachable roots——障碍在第 1 条的签名侧（此前的归因写错了）。

**这就是「今天 `vec.push(x)` 写不出来」的全部真相**：不是类型系统不支持，是**后端没有实例化键**，且它用「`T` 恰好被擦除了」当替身。

### 1.3 一个曾经存在的、真正的 bug：一次 emit 服务两个实例化

> **2026-12-01 已修**（`feat(codegen): monomorphize impl methods by instantiation`）。修法是「一律按实例化分裂符号」：每个实例化有自己的签名与自己的函数体，`ql_<implidx>_<name>__inst_<Comp>`（嵌套 `Pair[Pair[Int]]` → `__inst_Pair_Int`）。选「一律分裂」而不是「布局依赖时才分裂」的理由：布局无关只是 codegen 当下的判断，桥接方看不到，将来布局一变就要重审所有实例化；而且本节描述的问题本身就是签名不同却共用一个符号。实测 `Pair[Int]`（`{i64,i64}`）与 `Pair[Bool]`（`{i1,i1}`）现在各有 `@ql_1_tag__inst_Int` / `__inst_Bool` 两个 **布局不同**的符号，非泛型程序的 golden `.ll` 逐字节未变。

以下是修复前的形态，保留作为回归文档：

`two_instantiations_one_method.ql`：一个 `impl[T] Vec[T] { pub fn len }`，同时服务 `Vec[Int]` 与 `Vec[Bool]`。

```
define i64 @ql_1_len({ ptr, i64, i64 } %arg0) { ... }
call i64 @ql_1_len({ ptr, i64, i64 } %t8)
call i64 @ql_1_len({ ptr, i64, i64 } %t10)
```

**一个 body、一个符号服务两个实例化**。这里两个布局恰好相同（`Vec[Int]` 与 `Vec[Bool]` 的存储都是 `{ptr,i64,i64}`），所以「对」。一旦布局不同（`Pair[Int]` 是 `{i64,i64}`、`Pair[Bool]` 是 `{i1,i1}`），同一符号会被两种 ABI 调用——修复前被 `does not support receiver parameter type T` 挡住，**一旦第 2 步解禁就等于静默错编译**。这是本文第 7 节把「按 ABI 签名去重」写成硬约束的原因，也是 2026-12-01 的实现选择「一律按实例化分裂」而非「布局依赖时才分裂」的直接依据。

### 1.4 前端与 surface 的实测现状

> 下表是**修复前**（2026-11-30 / 12-01 早些时候）的实测矩阵，保留作为「哪些形态曾经走到发射端才炸」的记录。修复后的实测见紧随其后的 1.5。

| 形态 | check | build/run | 探针 |
| --- | --- | --- | --- |
| `impl Pair[T] { ... }`（隐式泛型）| **error** `:2:11: unresolved type T` ×2 | — | `impl_generic_header.ql` |
| `impl[T] Pair[T] { ... }` | ok | 见 1.1/1.2 | `impl_generic_explicit.ql` |
| `impl[T] Reader for Pair[T]`（trait）| **ok** | error `:3:42: does not support receiver parameter type T` | `trait_impl_explicit_generic.ql` |
| `impl Reader for Pair[Int]` | ok | run **7** | `trait_on_concrete_instantiation.ql` |
| `impl[T] Drop for Pair[T]`（先自己声明 `trait Drop`）| ok | run **0**（但 `drop` 未被 emit，见第 6 节）| `drop_generic_with_trait.ql` |
| `impl Drop for Pair[Int]`（同上）| ok | run **0** | `drop_concrete_with_trait.ql` |
| `extend[T] Vec[T] { pub fn size(self) -> Int }` | ok | run **9** | `extend_generic_vec_len.ql` |
| `extend Vec[T]`（隐式）| ok | run **9** | `extend_vec_implicit.ql` |
| `extend Vec[Int]` | ok | run **9** | `extend_concrete_vec_len.ql` |
| `extend [Int; 3] { pub fn sum3(self) -> Int }` | ok | run **6** | `extend_array_concrete.ql` |
| `extend[T] Vec[T] { pub fn put(var self, value: T) }` | ok | error `:2:41: does not support parameter type T` | `extend_generic_vec_T_param.ql` |
| `extend [T; N] { pub fn len_n(self) -> Int }` | ok | error `receiver parameter type T` | `extend_arr_len_only.ql` |
| `extend [Int; N] { pub fn len_n(self) -> Int }` | ok | error **`requires concrete array length for receiver parameter type [Int; N]`** | `extend_arr_int_len.ql` |
| `impl Vec[Int]` / `impl Vec[Bool]`（逐实例化手写）| ok | run **0 / 7 / 3** | `impl_concrete_instance_method.ql`、`impl_concrete_two_instances.ql` |
| `impl[T] Pair[Int] { pub fn n(self) -> Int }`（泛型块 + 具体目标）| ok | run **1** | `impl_generic_on_concrete_instance.ql` |
| `impl[U] Pair[Int] { pub fn m(self) -> Int }`（未用参数）| ok | run **2** | `impl_generic_unused_param.ql` |
| `impl Pair`（无泛型）on `Pair[T]` | **error** `unknown member nope` | — | `impl_nongeneric_on_generic_struct.ql` |
| `impl[T] Pair[T]{get}` + `impl Pair[Int]{get}`（重叠）| **error** `:4:65: ambiguous method `get` on type `Pair[Int]`; multiple matching methods found` | — | `overlap_generic_and_concrete_impl.ql` |
| `impl[T] Pair[T]{a}` + `impl[U] Pair[U]{b}`（两泛型块）| ok | — | `two_generic_impls_same_type.ql` |
| `impl Counter { pub fn add[U](self, x: U) -> Int }`（方法自带泛型）| ok | error `does not support generic functions yet` + `does not support parameter type T` | `method_generic_in_plain_impl.ql` |
| 无注解结构体字面量 + 泛型方法调用 `let p = Pair{first:7}; p.first_of()` | **error** `unknown member first_of on type Pair` | — | `call_generic_method_generic_ret.ql` |
| `let p: Pair[Int] = Pair{first:7}`（期望类型上下文）| ok | run **0** | `generic_struct_expected_ty_only.ql` |
| `Pair[Int] { first: 7 }`（值位置泛型实参）| **parser error** `expected `;` or end of block` | — | `call_generic_method_explicit_ctor.ql`（与 `docs/design/syntax.md:428-437` 一致）|

**已知的 `current-supported-surface.md` 需要改的行**（本次不改，另一 agent 拥有）：`:85`、`:87`、`:168`、`:245`、`:261` 把「泛型函数体一律被拒」当结论——更准确的表述是「泛型**自由函数**由解析前文本特化覆盖；泛型 **impl/extend 方法**在接收者布局 `T`-无关时已能 emit，`T` 进非擦除位置时被 `does not support parameter type / receiver parameter type / return type T yet` 拒」。`:233`（`extend [Int; 3]` 可加方法、泛型接收者不能 codegen）与实测一致；`:235`（`Box2[Int]{...}` 解析失败）与 `call_generic_method_explicit_ctor.ql` 一致。

### 1.5 修复后的实测（2026-12-01，`feat(codegen): monomorphize impl methods by instantiation`）

| 形态 | 结果 |
| --- | --- |
| `impl[T] Vec[T] { pub fn len(self) -> Int }` 同时服务 `Vec[Int]` / `Vec[Bool]` | **exit 42**，两个符号 `@ql_1_len__inst_Int` / `__inst_Bool`（`target\impl-mono\probe\vec_two.ql`） |
| 布局依赖 `T`：`impl[T] Pair[T] { pub fn first_of(self) -> T }` + `flip(var self)` | **exit 42**，`__inst_Bool({ i1, i1 })` vs `__inst_Int({ i64, i64 })`（`fixtures/codegen/pass/pair_method_instantiations.ql`） |
| 跨包：core 提供 `Vec[T]` + `impl[T] len`，app 调 `v.len() + b.len()` | **exit 42**，app 自己 emit 两份 `__inst_` |
| 泛型函数体：`impl[T] Vec[T] { pub fn fresh() -> Vec[T] { ... } }` | **exit 42**（原报 `does not support struct value type Vec yet`） |
| 泛型结构体字面量（**有**期望类型）：`let p: Pair[Int] = Pair { first: 7, second: 8 }` | **exit 42** |
| 无期望类型的泛型结构体字面量：`let p = Pair { first: 7, second: 8 }` | typeck 通过，build 报 `does not support task-handle alias analysis `Pair`` / `struct value type `Pair``（args 为空的裸 `Pair`），**未做反向推断** |
| `impl Pair[T] { }`（泛型写在 target 上） | 仍 `unresolved type T`，**且缺设计要求的引导诊断**（应落 `crates/ql-resolve/src/resolver.rs:202`） |
| 显式类型实参调用 `Vec[Int]::new()` / `vec_new[Int]()` | **parser error** `expected expression`；可用写法 `Vec.fresh()`（裸泛型类型名调关联函数） |
| 跨包**按值含 `T`** 的方法（`first_of(self) -> T` 跨包调用） | **exit 42**（2026-12-03 起）：桥侧原来在 `signature_mentions_generic_by_value` 里主动跳过这类方法，理由是「后端只支持 `T` 出现在指针后面」，该理由已过期——消费方自己的单态化会按用到的实例化各降低一份体。现在参数位（`push(var self, value: T)`）和返回位（`at(self) -> T`）都照镜像。见 `crates/ql-cli/src/dependency_bridge_generic_method_forwarders.rs` |
| 跨包**关联函数**（无接收者）：`impl[T] Bag[T] { pub fn new(capacity: Int) -> Bag[T] }` + `Bag.new(4)` | **exit 42**：镜像不再要求接收者，关联函数与有接收者的方法渲染进同一个 `impl[T]` 块 |
| 跨包方法体调用依赖自己的 `use`（`use std.memory.alloc_bytes as alloc_bytes`） | 消费方绑**同一路径同一名**时 **exit 42**（镜像体的调用在消费方一样能解析）；消费方没绑则该方法仍是镜像候选之外，与「另一个依赖的本地声明不跨包」同一条规则 |
| 跨包方法里构造本结构体（`return Holder { value: v }`） | **exit 42**：镜像块既然被渲染进消费方，结构体名本身不算「不可用的依赖名」 |
| `ql mir` 的实例化打印 | 仍**不带** `__inst_` 后缀（`body 0 tag (impl#1.method[0])`），与 5.2 的要求不符 |
| 非泛型程序 | 所有 golden `.ll` **逐字节未变** |

### 1.6 必须一起修掉的既有坑（与单态化无关，但会阻断迁移）

| 现象 | 证据 |
| --- | --- |
| 依赖包**只导出泛型模板**、自己一个实例化都不产生 | 该包**自己 build 就失败**：`LLVM IR backend foundation does not support receiver parameter type `T` yet` / `does not support return type `T``（`crates/ql-codegen-llvm/src/abi.rs`）。桥侧镜像解决的是「消费方看不到方法」，不是这一条：模板体在依赖包内没有可降低的实例化。当前每个可用的跨包泛型探针都要求依赖包内有 `pub fn make(...) -> Bag[Int]` 之类的实例化。后续要么让未实例化的模板不 emit（本轮已在 `crates/ql-codegen-llvm/src/emitter.rs` 的 `impl_instantiations` 空表分支试过，能消掉报错），要么让依赖包从 `.qi` 的消费方需求反向实例化 |
| 结构体字段不能叫 `data`：`data` 是 lexer 关键字 `TokenKind::Data`（`crates/ql-lexer/src/lexer.rs:566`）| `struct B { data: Int }` → `:1:12: expected field name`；`values`/`first`/`store` 正常（`field_named_data.ql`、`field_named_values.ql`、`field_named_first.ql`）。`stdlib/packages/array` 迁移时**不能用 `data` 当字段名** |
| 单字段结构体若写成单行或唯一字段无逗号也不报错……实际上**只有多字段 + 尾逗号才稳** | `one_field_inline.ql`、`one_field_multiline_nocomma_notrail.ql` 都报 `expected field name`；`arr_field_ok.ql`（`values: [Int; 3],` + `n: Int,`）ok。用探针写迁移样例时注意尾逗号 |
| `var self` 写回**未能复现**「静默丢失」（task-33 / `docs/design/builtin-methods.md:1`） | `var_self_writeback_concrete.ql`、`var_self_writeback_local_field.ql`、`var_self_through_field.ql` 三种形态 run 都得到写回后的值（exit 2）。**不要在没有新探针的情况下继续把这条当现状写**；也说明迁移到 `var self` 的 API 今天就能用 |

---

## 2. Step 0（bug，不是特性）：递归类型让编译器栈溢出

**最坏失败模式**：`ql build`/`ql run` 不打任何诊断、直接 `thread 'main' (NNNN) has overflowed its stack`，exit `-1073741571`。

### 2.1 最小复现

```ql
struct Node { next: *mut Node, value: Int }
fn main() -> Int { let n = Node { next: none, value: 1 }; return n.value }
```

（`rec_local_bind_only.ql`、`recursive_local_literal_norebind.ql`）。**触发条件精确实测**：

| 触发 | 不触发 |
| --- | --- |
| 自/互递归结构体 + **把该类型的值绑定到名字**（`let n = ...`，`BindPattern`）| 同一字面量作为**裸语句**：`Node { next: none, value: 1 };`（`rec_literal_stmt_nobind.ql`）|
| 从函数调用返回该类型再绑定：`let n = make()`（`rec_bind_from_call.ql`）| 作为实参直接传：`take(Node{...})`（`rec_call_with_literal.ql`）|
| 从 `const`/`static` 读该类型：`const HEAD: Node = ...; return HEAD.value`（`rec_const_no_bind.ql`、`recursive_const_read.ql`、`recursive_const_field_ptr.ql`、`recursive_const_array.ql`）| 只是声明、从不引用：`recursive_const_defined_noread.ql` |
| **按值互递归** + 触达布局：`struct A{b:B} struct B{a:A}` + `extern "c" { fn make_a() -> A; }` + `let a = make_a()`（`byvalue_cycle_bind.ql`）| 只有 `*mut` 环、且只 `let p: *mut Node = none`（`rec_ptr_local_bind.ql`）或只作形参（`rec_ptr_struct_param_use.ql`）|
| 泛型递归结构体 + 绑定：`struct Node[T]{next:*mut Node[T],value:T}` + `let n: Node[Int] = Node{...}`（`rec_generic_bind2.ql`）| `recursive_ptr_struct_plain.ql`（同结构体但只有 `main` 返回 0）|

`RUST_MIN_STACK` 试过 4 MiB 与 64 MiB，**都不改变崩法**——是无界递归，不是深度不够。

### 2.2 递归 walker 清单（按「需要加 visited 集」排序）

| # | 位置 | 递归路径 | 有无 visited | 备注 |
| --- | --- | --- | --- | --- |
| **W1** | `crates/ql-codegen-llvm/src/emitter.rs:6115 fn ty_contains_task_handles(&self, ty, span, diagnostics)`（真正的递归在 `:6127` 的 `ty_contains_task_handles_inner`） | `Ty::Pointer{inner}` → 递归 `:6136`；`Ty::Item`+Struct → `struct_field_lowerings` 后逐字段递归 `:6143-6170`；Enum 同理 `:6170-6188`；TypeAlias 展开 `:6192-6195` | **有**（`:6144-6148` 的 `Vec<(ItemId, Vec<Ty>)>` visited，出栈 `:6189`） | `*mut Node` → inner `Node` → 字段 `next: *mut Node` → 循环。调用点 `emitter.rs:6077 collect_task_handle_place_aliases`（`BindPattern` 分支 `:6091-6095`，`:6105` 调 `ty_contains_task_handles`），`collect_task_handle_place_aliases` 又被 `emitter.rs:3218` 调。**这是 2.1 全部复现的主凶** |
| **W2** | `crates/ql-codegen-llvm/src/emitter.rs:8499 fn loadable_abi_layout(&self, ty, span, context)` | `Ty::Item`+Struct 分支 `:8543-8571`：`struct_field_lowerings` 后逐字段 `self.loadable_abi_layout(&field.ty, ...)`；Enum 分支同理 | **无** | 只要有一条路径要求聚合的「可搬动布局」就会进；网上的 `const` 读 `Constant::Item` 就走到这里 |
| **W3** | `crates/ql-codegen-llvm/src/emitter.rs:8439 pub(crate) fn lower_llvm_type` | `:8473-8496` `Ty::Item` → `struct_field_lowerings` → 逐字段 `lower_llvm_type` | **无**（且它构造的是**字符串**，本身无法用 visited 剪枝）| 无界**按值**类型（`struct A{b:B} struct B{a:A}`）在这里也会无限展开；正确做法是在 typeck 就把「无穷大类型」判成错误，见 2.4 |
| **W4** | `crates/ql-codegen-llvm/src/emitter.rs:8637 pub(crate) fn enum_lowering` | `:8643` 取 `Ty::Item` → 逐 variant 字段 `lower_llvm_type` | **无** | 与 W2/W3 同一类 |
| **W5** | `crates/ql-codegen-llvm/src/analysis.rs:1739 fn ty_contains_task_handles_in_runtime_item(module, resolution, ty)`（递归在 `:1749` 的 `_inner`） | `Ty::Array`/`Ty::Pointer{inner}` → 递归 `:1757`（递归调用在 `:1758`）；Tuple `:1760-1762`；`Ty::Item`+Struct → 逐字段 `:1763-1781` | **有 visited**（`:1753` 的 `HashSet<ItemId>`，`if !args.is_empty() \|\| !visited.insert(*item_id) { return false }` 在 `:1764`；`struct_decl.generics.is_empty()` 闸在 `:1772`），因此**在泛型上自限**，指针环也已被 visited 截断 | 入口 `analysis.rs:1691 runtime_task_backed_item_value` ← `Constant::Item` 处理（`emitter.rs:855-863` 的 `collect_guard_expr_callees` 分支、`:877-880` 的 import 分支、`:1018`）。**这是 2.1 里 `const`/`static` 那条的次因** |
| W6 | `crates/ql-codegen-llvm/src/emitter.rs:5960 fn is_useful_expected_temp_type(ty)` | 只递归 `Ty::Item` 的 `args` | 只走实参，终止 | 无 bug，列出以免误改 |

`crates/ql-codegen-llvm/src/layout.rs`（**至今 268 行**）放 `LoadableAbiLayout`、`StructFieldLowering`、`EnumLowering`、`PreparedFunction`、`ResolvedProjectionStep` 这些**数据结构**，另加 `SignatureTable`（见本文件 5.2 的实例化签名选用），**没有任何遍历类型的递归 walker**——任务描述里「`layout.rs` 里还有一个递归 walker」的说法**不成立**，已实测核对（2026-12-01 再次核对）。

`crates/ql-codegen-llvm/src/abi.rs:38 lower_llvm_type`（自由函数版）与 `:110 loadable_abi_layout`（`#[cfg(test)]`） 是 Item 无关的 fallback / `#[cfg(test)]` 版本，不参与上述路径。

### 2.3 修法（W1/W2/W5 一个形状，W3/W4 另说）

**已实现（2026-12-01，实测）**，最终形状与本节最初的草案不同，以这里为准：

- **W1 `ty_contains_task_handles`（`crates/ql-codegen-llvm/src/emitter.rs:6115`）**：改成 `ty_contains_task_handles_inner(..., visited: &mut Vec<(ItemId, Vec<Ty>)>)`，进入 `Ty::Item` 前 `if visited.contains(&key) { return false }`，出栈时 `visited.pop()`。用 `Vec` 而不是 `HashSet`，因为 `Ty` 没有 `Ord`，且这里要的是「当前路径上的集合」而非全局去重（兄弟字段可以合法地命名同一类型）。
- **W5 `ty_contains_task_handles_in_runtime_item`（`crates/ql-codegen-llvm/src/analysis.rs:1739`）**：同样拆出 `_inner` 并传 `HashSet`（`:1749` 的签名、`:1744` 的 `&mut HashSet::new()`），所以 `const`/`static` 那条路径（它是 2.1 里 `const` 崩溃的次因）也不再爆栈。
- **W2/W3/W4（`loadable_abi_layout`、`lower_llvm_type`、`enum_lowering`）没有用 visited 剪枝**——它们返回的不是 `bool`（`lower_llvm_type` 构造字符串），加 visited 要改签名且被 `renderer.rs` 近 80 处 `&self` 调用。实际做法是 `crates/ql-codegen-llvm/src/emitter.rs:74` 的 `thread_local! { ... }`（`:83` 的 `static TYPE_UNFOLDING: std::cell::RefCell<Vec<(ItemId, Vec<Ty>)>>`）+ `TypeUnfoldingGuard`（`:89` 定义、`:95-106` 的 `enter`、`:109-118` 的 `Drop`，成对入出栈），命中即报
  `recursive type `{ty}` has no finite layout for {context}`。**这才是这一族 walker 的修法**，不是「加 visited 返回保守值」。
- W3/W4 的「按值无穷大类型」仍然应该在 typeck 变成诊断，已按 2.4 落地：新 `crates/ql-typeck/src/type_size.rs`（`check_module`，由 `crates/ql-typeck/src/checker.rs` 的 `analyze_module` 调用）报 ``recursive type `A` has infinite size; the cycle is A.b -> B.a -> A``，按环成员 `BTreeSet<Vec<usize>>` 去重（按最小 index 去重会把整条环吞掉，已修正）。
- 回归：`crates/ql-typeck/tests/type_size.rs`（8 个用例）+ `ramdon_tests/executable_examples/76_sync_recursive_struct_via_pointer.ql`（`*mut Node` 递归，exit 42）。既有 383 份 golden `.ll` 一个字节都没变。
- 注意本节的**推断性**已经过时：2.2 表格里「有无 visited」是修复前的勘察，修复后 W1/W2/W5 都已被上述两种机制覆盖；表格本身保留作历史。

### 2.4 顺带补的语义缺口（实测）

`struct A { b: B } struct B { a: A }` **`ql check` 通过**（`byvalue_cycle_checked.ql`），只有 `ql build` 崩。按值互递归类型「无穷大」，语言必须报错。今天 typeck 只有**别名环**检查：`crates/ql-typeck/src/typing.rs:443 check_alias_cycles` / `:475 alias_cycle_chain` / `:510 collect_alias_items_in_type`（报 `cyclic type alias`）。缺一条对称的**结构体/枚举按值环**检查：从每个 struct/enum 出发，沿「不经指针/不经 `Task`」的字段边做 DFS，回到起点即报 `recursive type `A` has infinite size`，并把环上的字段标出来。这也顺带让 W3/W4 不可能被喂进无穷大类型。

---

## 3. 选型：三条路，选 (a)

| 方案 | 做法 | 为什么 | 结论 |
| --- | --- | --- | --- |
| **(a) MIR 层单态化** | 在 `ql-mir` 之后、`ql-codegen-llvm` 之前，按 `(FunctionRef, Vec<Ty>)` 收集实例化，复制 body 并把 `T` 替换成具体类型，产出带实例化键的符号 | 类型实参**已经**在 `Ty::Item.args` 里一路走到 codegen（`crates/ql-codegen-llvm/src/emitter.rs:8586 struct_field_lowerings` 就在做 `generic_type_substitutions` + `substitute_generic_ty`）；MIR 是唯一「既有 CFG、又有 typeck 类型表可查」的位置（`crates/ql-mir/src/module.rs`、`crates/ql-typeck/src/checker.rs:128` 的 `TypeckResult`）| **采用** |
| (b) textual specialization（包间现在用的）| 解析前把源码里泛型函数**按调用点复制一份文本**，改名 `__ql_bridge_local_..._generic_Int` | 已实测：它**能**改到 `impl`/`extend` 方法体里的调用点——`spec_from_impl_method.ql` 的 IR 是 `define i64 @ql_2_m(...) { %t0 = call i64 @ql_4___ql_bridge_local_id__generic_Int(i64 6) }`（符号里的 `ql_<模块>_<index>_<name>` 前缀今天的形态见 `crates/ql-codegen-llvm/src/naming.rs:541-553`，`__inst_` 后缀见 `:555-564`），即方法体里的 `id(6)` 被换成了特化副本。**但它做不了本文要的事**，因为它做的是「把**自由函数**按调用点复制」，方法本身仍是 `impl[T]` 的原始签名：①`crates/ql-cli/src/build_source_rewrites.rs:41` 只遍历 `ItemKind::Function`（泛型自由函数），`impl`/`extend`/`trait` 方法**永远不是特化源**；②它的类型推断是自带的字符串推断（`inferred_types.rs`、`call_inference.rs`），**穿不过泛型结构体实参**：`impl_generic_calls_generic_free.ql`（`fn grow[T](v: Vec[T])` 被方法体以 `Vec[Int]` 调）与 `spec_from_impl_concrete_generic_struct.ql` 都直接 `does not support generic functions yet`；③替换是**标识符字符串替换**（`crates/ql-cli/src/dependency_generic_bridge/substitutions.rs` 的 `TypeSubstitutions = BTreeMap<String, String>`、`rendering.rs:107 replace_generic_identifiers`），同名标识符会被一起改（capture 风险），且看不见 `Ty`。成本侧：`crates/ql-cli/src/dependency_generic_bridge/` 37 个文件 6563 行、`crates/ql-cli/src/dependency_bridge*.rs` 48 个文件 6894 行 | **不作为方法单态化的路径**。保留它只服务跨包已签名的特化（见第 9 节非目标 3）|
| (c) 全程序 union 下界 | 每种泛型一个 body，`T` 的所有实例化取联合体 | 布局不可预测（`docs/design/type-system.md` 红线「不提供破坏布局可预测性的隐藏装箱」）；`Pair[Int]`/`Pair[Bool]` 会变成 `{ union {i64,i1}, ... }`，FFI/`extern "c"` 边界立刻废掉；错误信息也退化成「union 不匹配」 | **拒绝** |

**(a) 的一句话理由**：单态化需要的唯一新东西是「body 的实例化键」，而类型实参已经在 `Ty::Item.args`、调用目标已经在 `MemberTarget::Method`/`FunctionRef` 里记着；把它做成 MIR 变换**不需要重做推断**，也不会引入新的布局自由度。

### 3.1 「擦除」不丢：实例化后的去重

(a) 有个直接可用的优化，而且它解释了 1.1：

- 实例化的**键**是 `(FunctionRef, Vec<Ty>)`（语义正确性要求）。
- **发射**时按 **ABI 签名**（形参/返回的 LLVM 类型串，`crates/ql-codegen-llvm/src/emitter.rs:1097 build_signature` 已经算出每一形参的 `ParamSignature`）再去重一次：两个实例化签名相同就**只 emit 一份 body，两个调用点都指向它**。
- 于是 `Vec[Int]`/`Vec[Bool]` 的 `len` 仍然只出现在 IR 一次（**与今天行为一致，今天靠「布局恰好相同」侥幸得到**），但 `Pair[Int]`/`Pair[Bool]` 的 `get` 会得到两个不同符号——1.3 的静默错编译被结构性排除。
- 去重是「相同签名必须相同 body」的**信任**：需要（且只需要）在 `T` 只出现在擦除位置时才成立。因此发射端必须**校验收敛**：同一签名的两个实例化，其 body 里出现的常量/字段索引/被调符号必须一致，不一致就报 `monomorphization produced two different bodies for one ABI signature (internal bug)`。这条断言是单态化 pass 的**验收信号**（第 8 节第 3 步）。

---

## 4. 流水线落点与各 crate 的增量

现有顺序（`crates/ql-analysis/src/package.rs:32-37 analyze_source`）：

```
parse_source → lower_module(hir) → resolve_module → analyze_types(typeck)
             → lower_mir_with_typeck → analyze_borrowck
```

codegen 的输入是 `CodegenInput { module_name, mode, inline_runtime_support, hir, mir, resolution, typeck, runtime_hooks }`（`crates/ql-codegen-llvm/src/api.rs:18` 的 `CodegenInput`、`:36 emit_module`）。**单态化放在 `lower_mir_with_typeck` 之后、`analyze_borrowck` 之前**——理由：borrowck 是「每个 body 一次」的分析（`crates/ql-borrowck/src/analyze.rs`），让它**对实例化后的 body 跑**，否则每个实例化都要在借用检查里被特殊对待；而 borrowck 今天只读 MIR（cleanup 现在有 `Defer` 与 `Drop` 两种，见 `docs/design/destructors.md` 第 3 节；实测于 2026-12-02），不需要新的类型信息。

| crate | 增量 | 具体物件 |
| --- | --- | --- |
| `ql-resolve` | 无（不改）| — |
| `ql-typeck` | ①新增「按值无穷大类型」诊断（2.4）；②让 `MemberTarget`/`FunctionRef` 之外再暴露**接收者类型**给单态化（今天由 `TypeckResult::expr_ty` 已有，可能不用改）；③`compatible_with` 里 `Ty::Generic(_)` 与任何类型兼容的写法（`crates/ql-typeck/src/types.rs:119-128`）**保持不变**，但 impl 选择要加「更具体者优先」规则（第 7 节）| `crates/ql-typeck/src/types.rs`、`crates/ql-typeck/src/typing.rs:3969 select_method_target`、`crates/ql-typeck/src/checker.rs` |
| `ql-mir` | ①`BodyOwner` 增实例化承载（见 5.1）；②`MirModule` 增 `instantiations` 索引与 `body_for(key)`；③新增 `instantiate` 模块（复制 body + 类型替换）；④`render.rs` 让 `ql mir` 打出实例化后缀 | `crates/ql-mir/src/module.rs:43`（`pub enum BodyOwner`）、`crates/ql-mir/src/render.rs`、新 `crates/ql-mir/src/instantiate.rs` |
| `ql-codegen-llvm` | ①`library_function_refs` 不再过滤方法级 `generics`（`crates/ql-codegen-llvm/src/naming.rs:647 library_function_refs`）；②`build_signature` 去掉 `emitter.rs:1124-1129` 的「generic functions yet」拒绝，改为「签名由实例化后的类型算」；③`receiver_param_type` 接受「实例化后的目标类型」而不是 impl 块的裸目标（`naming.rs:696`）；④符号名加实例化后缀（5.2）；⑤`emitter.rs:690 collect_reachable_functions` 的 `visited` 键从 `FunctionRef` 换成「带实例化的 `FunctionRef`」——**这一条不改就会两个实例化共享一个 body** | `naming.rs`、`emitter.rs`、`abi.rs` |
| `ql-cli`/`ql-driver` | ①`crates/ql-cli/src/build_source_rewrites.rs:29` 的 `render_local_generic_function_specializations`（遍历 `ItemKind::Function` 在 `:41`）在方法上**不再需要**（单态化接管），保留仅做跨包；②`ql check --sync-interfaces` 的 `.qi` 接口里，泛型 impl 方法的表示要带上「泛型块」而不是摊平成具体方法 | `crates/ql-cli/src/build_source_rewrites.rs`、interface 写出侧 |
| `ql-analysis` | 插入 pass 调用点 | `crates/ql-analysis/src/package.rs:32-37` |

### 4.1 一个被低估的耦合：MIR 的 local **没有类型**，codegen 去 typeck 查

`crates/ql-mir/src/decl.rs:8 LocalDecl { name, span, mutable, kind, origin, scope }`——**没有 `ty`**。codegen 每次要局部量的类型都去 `typeck.local_ty(hir_local)`（`crates/ql-codegen-llvm/src/emitter.rs:4749`、`:6012`）或 `typeck.expr_ty(expr)`（约 40 处）。

**因此单态化必须同时产出「这个实例化 body 的类型视图」**，否则 codegen 拿到的仍是含 `Ty::Generic("T")` 的类型，等于没单态化。三条可选实现：

| 方案 | 做法 | 代价 |
| --- | --- | --- |
| **S1（推荐）** | 单态化 pass 同时产出 `HashMap<(BodyOwner, Vec<Ty>), TypeView>`，`TypeView` 是 `expr_types`/`local_types`/`pattern_types` 的**按实例化替换后的覆盖层**；codegen 的查类型入口收口成 `self.ty_of(expr)`/`self.local_ty(local)` 两个 helper，先查当前 body 的实例化视图 | 一次性把 40 处 `input.typeck.expr_ty` 收口；`TypeckResult` 不动 |
| S2 | `TypeckResult::instantiate(owner, generics, args) -> TypeckResult`，每个实例化克隆一份 | 内存 × 实例化数；但实现最省事，可作为第一步的临时形态 |
| S3 | 把 `ty` 塞进 `LocalDecl` / `Rvalue::Call` 等 MIR 节点 | 与 `docs/design/type-system.md`「类型只有一个来源」的设计冲突，且改动面横跨 `ql-mir` 全 crate |

S1 里「当前 body 的实例化」是 codegen 的**新全局状态**（`Emitter` 里一个 `current_instantiation: Option<InstantiationKey>`），因为 `emit` 的循环（`crates/ql-codegen-llvm/src/emitter.rs:152` 的 `fn emit`、`:168-192` 按实例化逐个 `build_signature`、`:206-219` 的 `prepare_function` 循环）是「按 body 逐个准备与渲染」。

> **2026-12-01 实现选择：比 S1 更省的一档，没有引入 `TypeView` 也没有 `current_instantiation` 全局态。** 签名上带 `substitutions: Vec<(String, Ty)>`，codegen 需要类型时调 `signature.specialize_ty(ty)`（`crates/ql-codegen-llvm/src/layout.rs:100`）就地替换。`local_types` 的耦合用一处修改解掉：`seed_local_types`（`crates/ql-codegen-llvm/src/emitter.rs:5995`）在处理 `LocalOrigin::Binding` 时把 typeck 给的类型过 `specialize_ty`。因此 S1 的「收口 40 处 `input.typeck.expr_ty`」**不需要做**——绝大多数位置拿到的本来就是具体类型（`Vec[Int]`、`Pair[Bool]`），含 `Ty::Generic` 的只有声明侧那几个入口。`TypeckResult` 不动（与 S1 一致）。

---

## 5. 方法调用怎么落到实例化

### 5.1 MIR 侧的键

今天（`crates/ql-mir/src/module.rs:42-46`）：

```rust
pub enum BodyOwner {
    Item(ItemId),
    TraitMethod { item: ItemId, index: usize },
    ImplMethod { item: ItemId, index: usize },
    ExtendMethod { item: ItemId, index: usize },
}
```

**没有实例化位**。设计上二选一，推荐前者的形状（`BodyOwner` 保持 `Copy` 会因此破掉——`HashMap<BodyOwner, BodyId>` 的键今天也是 `Copy`）：
```rust
// 方案 A（推荐）：单态化后的 body 有自己的 owner 变体
pub enum BodyOwner {
    Item(ItemId),
    TraitMethod { item: ItemId, index: usize },
    ImplMethod { item: ItemId, index: usize },
    ExtendMethod { item: ItemId, index: usize },
    /// 单态化产物；`owner` 指向泛型原 body 的归属，`args` 是完整替换后的类型实参
    Instantiated { owner: Box<BodyOwner>, args: Vec<Ty> },
}
```

```rust
// 方案 B：不碰 BodyOwner，加一层索引
pub struct MirModule {
    /* … */
    instantiations: HashMap<(BodyOwner, Vec<Ty>), BodyId>,
}
```

方案 A 的好处是 `body_for_owner`（`module.rs:26`）与 codegen 的 `function_body_owner`（`crates/ql-codegen-llvm/src/naming.rs:686`）可以继续保持「一个函数 = 一个 owner = 一个 body」的等式；坏处是 `BodyOwner` 不再 `Copy`，`ql-mir` 内部有若干按值传的位置要改成引用。方案 B 改动小，但「一个 owner 多个 body」会让 `body_lookup` 的语义分叉，且 `MirModule::body_for_owner(owner)` 的**所有调用点**都要意识到自己可能只拿到底版。

**实例化键的完整内容**（`InstantiationKey`）：

```
struct InstantiationKey {
    function: FunctionRef,        // ImplMethod{item,index} / TraitMethod / ExtendMethod / Item
    impl_args: Vec<Ty>,           // impl 块的 generics 一一对应的实参（来自接收者 Ty::Item.args）
    method_args: Vec<Ty>,         // 方法自己 generics 的实参（见非目标：一期可为空）
}
```

`impl_args` 的来源是**接收者的 `Ty::Item { item_id, args }`**——它由 `MemberTarget::Method`（`crates/ql-typeck/src/checker.rs:16` 的 `MethodTarget`、`:201` 的 `known_types`）指向的方法所在 impl 块 + 调用点 `TypeckResult::expr_ty(被调成员表达式的对象)` 共同决定。

> **2026-12-01 实现选择：没有 MIR 侧实例化副本，`BodyOwner` 未改。** 实测证明不需要方案 A 或 B：codegen 在 `emit()` 的 prepared 循环里对**同一个 `MirBody`** 按每个实例化重新 `prepare_body`，类型从签名侧 `substitutions`/`specialize_ty` 出，实例化的**键与内容**由 `crates/ql-codegen-llvm/src/mono.rs` 的 `ImplInstantiation { item_id, substitutions, args, receiver_ty }` + `block_instantiations()` 维护（遍历 `hir.items` 的 `Impl`/`Extend`，用 `typeck.known_types()`（`crates/ql-typeck/src/checker.rs:201`，新增）收集每个泛型结构体被用到的具体实参表，跳过残留 `Generic`/`Unknown`，按 `ty_symbol_component` 排序保证确定性）。`SignatureTable::insert` 按 `impl_args` 分裂，`signature_for_call(fn, || 接收者类型)` 选（唯一实例化时不求值接收者类型；多实例化且判不出接收者类型时返回 `None` 而不是瞎猜）。收益：MIR 无副本，`MirModule::body_for_owner` 的语义不分叉（方案 B 的主要风险）。代价：`ql mir` 打印不带实例化后缀，见 5.2。

### 5.2 符号命名

今天：`llvm_symbol_name(module_identity, item_id, name) -> "ql_{module}_{index}_{sanitized}"`（`crates/ql-codegen-llvm/src/naming.rs:546`，实测于 2026-12-02），方法用 `hir.function_owner_item(function_ref)` 的 index（`emitter.rs:1208`，`symbol_name` 在 `:148`），于是 `first_of` 的符号带模块前缀——1.3 的碰撞源已经从「同模块内 item index 相同」缩小到「模块身份相同」，`instantiated_symbol_name`（`naming.rs:561`）再往后加 `__inst_<类型>`。

设计：

```
ql_{impl_item_index}_{method_name}                      // 无实例化（今天形态，保留）
ql_{impl_item_index}_{method_name}__inst_{A..}_{B..}   // 实例化后缀
```

- 类型实参的拼写直接复用已有的 sanitize：`Int` → `i64`？**不**——请用**类型名而非 LLVM 类型**，避免 `Int`/`I64` 同一 LLVM 类型却不同实例化撞名：`ql_1_get__inst_Int`、`ql_1_get__inst_Bool`。嵌套类型（`Vec[Bool]`）拼成 `Vec_Bool`。长度泛型带数值：`arr3`。
- 与现有跨包特化前缀 `__ql_bridge_local_<module>_<symbol>__generic_<Arg>`（`crates/ql-cli/src/dependency_generic_bridge/rendering.rs:137-159`）**刻意不共用前缀**：那一个是「跨包已签名的文本副本」，这一个是「同 crate 的单态化」，两者将来若撞名，是 `__generic_` 与 `__inst_` 的语义差异，不该混。
- `ql mir`/`ql ownership` 的打印也要带后缀（`crates/ql-mir/src/render.rs`），否则 1.3 那种「一个 body 服务两个实例化」在调试输出里**看不出来**——今天的 `ql mir` 正是一个函数名打一次。

### 5.3 方法选择层要补的两条规则（实测已暴露）

1. **更具体者优先**。今天 `impl[T] Pair[T]{get}` + `impl Pair[Int]{get}` 报 `ambiguous method `get` on type `Pair[Int]`; multiple matching methods found`（`overlap_generic_and_concrete_impl.ql`，消息在 `crates/ql-typeck/src/typing.rs:3666`）。原因是 `compatible_with`（`crates/ql-typeck/src/types.rs:119-128`）把 `Ty::Generic(_)` 写成与任何类型兼容，`select_method_target`（`crates/ql-typeck/src/typing.rs:3969-4028`）因此线性扫出两个候选。设计上必须定一条：**具体实例化 impl 优先于泛型 impl**（Rust/Swift/C++ 都是这个方向，且它让「stdlib 提供泛型默认实现、用户可对某个实例化特化」成为可能），做法是在候选里按「目标类型中 `Ty::Generic` 的个数」排序，取最少者；相等才算 ambiguous。**这是单态化之外必须一起改的一条**，否则迁移 stdlib 时无法特化。
2. **期望类型要能向下传给结构体字面量**。今天 `let p = Pair{first:7}` 得到 `Pair`（args 空），于是 `p.first_of()` 报 `unknown member first_of on type Pair`（`call_generic_method_generic_ret.ql`）；`let p: Pair[Int] = Pair{first:7}` 就一切都好。单态化按 `args` 建键，**args 为空就没有键**。因此第 1 步必须包含：结构体字面量在无期望类型时，按**被调用方法的接收者**反向推断（`v.push(5)` 里 `v` 的类型已由绑定给出，通常没问题；但 `Pair{first:7}.first_of()` 这类链式就要）。这条**可以推到第 4 步**，并在中间用一条明确诊断兜住：`cannot infer type arguments for `Pair` here; write `let p: Pair[Int] = ...``。

---

## 6. 泛型类型上的 `Drop` glue

`docs/design/destructors.md` 已存在（366 行），其 §十 把「泛型类型上的 `Drop`」列为非目标并写明「等 monomorphization」。实测复核后**那条结论成立，但失败条件比 `destructors.md` 写的更窄**——和 1.2 是同一件事：**失败发生在「方法被发射」时，不在「方法被定义」时**。

| 形态 | 实测 |
| --- | --- |
| `impl[T] Drop for Pair[T] { pub fn drop(move self) { } }`，**从不调用** | `ql build` ok、`ql run` **exit 0**；`.ll` 里只有 `ql_3_main`/`main`，**`drop` 根本没被 emit**（`drop_generic_with_trait.ql`）|
| 同上 + 真的调用 `p.drop()` | error `:3:40: does not support receiver parameter type T`（`drop_generic_reached.ql`）|
| `impl Drop for Pair[Int]` + 调用 | **exit 0**，能跑（`drop_concrete_with_trait.ql`、`drop_concrete_reached.ql`）|
| `impl[T] Pair[T] { pub fn tag(self) -> Int }`（布局相关字段 `first: T`）+ 调用 | error `:3:30: does not support receiver parameter type T`（`drop_generic_readonly_self.ql`）|
| 不自己声明 `trait Drop` 直接 `impl Drop for X` | `unresolved type `Drop``（与 `destructors.md:28` 一致）|

即：`destructors.md:35` 的「泛型 `impl Drop` 被后端拒」是**对的**，只要那个方法会被发射（被调用、或在 library 模式被收进 roots）。`drop_generic_with_trait.ql` 的 exit 0 **不是支持**，是「没人调用所以没人发射」——这正是 1.2 的另一张脸，也是本文主张「`ql check` 通过率不能当能力证明」的原因。

对单态化的要求：

1. `Drop` glue 按**实例化**生成：`impl[T] Drop for Vec[T]` 的 glue 在 `Vec[Int]` 与 `Vec[Bool]` 上是两份（`Vec` 的 `store` 是 `*mut T`，glue 会 `free`，但 `T` 的析构若存在就要分叉）。
2. `Drop` 的实例化**不能靠 ABI 签名去重**——析构体是用户代码，两份签名相同但 body 不同时必须各自 emit（第 3.1 的收敛断言会因此误报，需要在 glue 实例化上关掉它，或者把它放宽成「body 指令序列一致才合并」）。
3. `CleanupKind` 今天只有一个变体（`Defer { expr: ExprId }`，`crates/ql-mir/src/scope.rs`），`docs/design/destructors.md` §九 列的 7 处单臂 `match` 都要扩（`crates/ql-codegen-llvm/src/emitter.rs:736`/`:739`、`:1838`/`:1849`、`:2894`/`:2903`、`:4479`/`:4485`、`crates/ql-codegen-llvm/src/renderer.rs:173`/`:174`、`crates/ql-borrowck/src/analyze.rs:3069`/`:3083`、`crates/ql-mir/src/render.rs:272`/`:273`）。单态化**不引入**新的 cleanup 种类，因此这两件事可以并行，但 `Drop` 落地时 `CleanupKind::Drop { instantiation }` 必须带实例化键——**这是它与单态化唯一的耦合点**。
4. 一期允许 `impl Drop for X[Int]`（逐实例化手写，实测可用）作为逃生口；泛型 `impl[T] Drop` 只在第 5 步开放，并在第 1–4 步给出明确诊断 `generic `Drop` impls need monomorphization; write `impl Drop for X[Int]` for now`（今天是后端报 `receiver parameter type T`，属于坏错误信息）。

---

## 7. Surface：`impl Pair[T]` 还是 `impl[T] Pair[T]`

**决定：语言只接受 `impl[T] Pair[T]`；`impl Pair[T]` 是错误，并给出带修法的诊断。**

实测依据：

| 事实 | 证据 |
| --- | --- |
| `impl Pair[T]` 今天：`:2:11: unresolved type T` + `:3:28: unresolved type T` | `impl_generic_header.ql` |
| 解析上只有前置 `[..]` 会被当成 impl 的 `generics`：`parse_impl`（`crates/ql-parser/src/parser/item.rs:307-350`）第一行 `let generics = self.parse_generic_params()?;`（`:308`）然后才 `parse_type()` 目标（`:309`） | 源码 |
| 解析器**能**读 `impl Pair[T]`（目标是 `Pair[T]`，`generics` 为空），是 resolve 期才 unresolved | 同上 |
| `impl[T]` 与目标里的 `T` 目前是一条**同名约定**、不是作用域连接：resolve 只做 `bind_generics(scope, &impl_block.generics)`（`crates/ql-resolve/src/resolver.rs:202`），目标类型里的 `T` 靠这条绑定被识别成 `TypeResolution::Generic` | 源码 |
| `extend` 已经两种写法都收：`extend[T] Vec[T]` 与 `extend Vec[T]`（解析器对 `[` 做投机 + 回滚，`crates/ql-parser/src/parser/item.rs:354-367` 的 `parse_extend`），两种都 exit 9 | `extend_generic_vec_len.ql`、`extend_vec_implicit.ql` |
| `impl[U] Pair[Int]`（泛型块、未用参数）也能检查能跑 | `impl_generic_unused_param.ql` |

理由：`extend` 两种都收是历史包袱（它需要 `extend [T; N]` 这种「泛型只出现在目标里」的形态，解析器只能投机），但 `impl` 侧**没有这个包袱**，而 `impl Pair[T]` 今天是一条不可用的死路。**一条语法只留一种写法**（UNIX 式：不做两套等价拼法）。诊断要求：

```
error: impl block generics must be declared before the target type
  impl Pair[T] { ... }
       ^^^^^^^
  note: the block’s generic parameters are the only source of `T` in the target
  help: write `impl[T] Pair[T] { ... }`
```

实现点：`crates/ql-resolve/src/resolver.rs:202` 附近，当 `impl_block.generics.is_empty()` 而 `lower_type(target)` 里出现 `Ty::Generic` 时就报这一条（比 `unresolved type T` 早一步、且在正确的 span 上）。**不要**改成「自动从目标里收集 `T`」——那会让 `impl[T] Pair[T]` 与 `impl Pair[T]` 从「同一语义的两种拼法」变成「隐式泛型」，进一步增加表面自由度。

同理要定的两条：

- **`impl[T]` 的泛型参数必须全被目标用到**：`impl[U] Pair[Int]` 今天能跑（`impl_generic_unused_param.ql`），但它让单态化的键多出一个「不影响布局」的维度（`(Pair[Int], [X])` 与 `(Pair[Int], [Y])` 会是两个键、然后被 ABI 去重合并）。一期**允许**（与 Rust 不同，代价只是键空间），但在第 3 步的收敛断言里会以「同签名不同实例化」出现——因此**建议报 warning**而不是 error。
- **同一方法只能有一个最具体 impl**：见 5.3 第 1 条。

---

## 8. 五步实施顺序（每步一个可观察验收信号）

**第 0 步（bug，先做）**：递归布局 walker 加 visited + 按值无穷大类型诊断。
- 验收：`rec_local_bind_only.ql`、`rec_bind_from_call.ql`、`rec_const_no_bind.ql`、`rec_generic_bind2.ql` **`ql build` 不再崩**（应当直接成功或给出明确诊断）；`byvalue_cycle_bind.ql` / `byvalue_cycle_checked.ql` 报 `recursive type ... has infinite size` 且 `ql check` 即失败；`cargo test -p ql-codegen-llvm` 与现有 `fixtures/codegen/` 全绿。

**第 1 步**：surface 收口 + 表格错误信息。
- `impl Pair[T]` → 第 7 节那条诊断（带 `help:`）；`impl[T] Drop for X[T]` → 第 6 节第 4 条那条诊断；`method_generic_in_plain_impl.ql` 的方法自带泛型 → `generic methods need monomorphization (not implemented yet)`，而不是 `does not support parameter type T`。
- 验收：四个探针的 `ql check` 输出逐字变成上述文本；`impl_generic_explicit.ql` 仍 ok。

**第 2 步**：`ql-mir` 的实例化骨架（**不发射**，先把键与视图造出来）。
- `BodyOwner::Instantiated`（或方案 B 索引）+ `InstantiationKey` + `TypeView` 覆盖层 + `render.rs` 带后缀；`ql mir` 能打出 `body 3 get__inst_Int (impl#1.method[0] inst=[Int])`。
- 验收：`vec_push_called2.ql` 的 `ql mir` 输出里**出现两个 body**（`push inst=[Int]`），且**不发射任何 LLVM**；`ql mir` 现有输出对非泛型文件逐字不变（回归）。

**第 3 步**：codegen 消费实例化（**只做 `T` 在参数/返回/局部量上的替换，不做去重合并**）。
- `library_function_refs` 放开方法级 `generics`；`build_signature` 去掉 `:887-892` 拒绝；`receiver_param_type` 用实例化后的目标类型；符号加 `__inst_` 后缀；`collect_reachable_functions` 的 `visited` 键换成带实例化的 `FunctionRef`；类型查询收口到 S1 的 `ty_of`/`local_ty`。
- 验收：`vec_push_called2.ql`（`v.push(5)`）**run 得到期望值**；`abi_collision_two_layouts.ql`（`Pair[Int].tag()` + `Pair[Bool].tag()`）**两个不同符号、各自 run 对**；`vec_method_wanted.ql` 的 IR 里 `ql_1_len` 仍然只有一份（去重前的中间态可以先允许两份，但**不允许一份服务两种布局**）。

**第 4 步**：ABI 签名去重 + 收敛断言 + 期望类型下传。
- 验收：`two_instantiations_one_method.ql` 的 IR 里 `ql_1_len` **恰好一份**且两个调用点都指向它；`abi_collision_two_layouts.ql` **两份**；收敛断言（3.1）在任何 `fixtures/` 上都不触发；`call_generic_method_generic_ret.ql` 报第 5.3 第 2 条那条 `cannot infer type arguments` 诊断（或直接修好推断）。

**第 5 步**：stdlib 迁移 + 泛型 `Drop`。
- `stdlib/packages/array/src/lib.ql`（299 行、22 个 `pub fn`：10 个定长数组 helper + `Vec[T]` 的 10 个方法 + `vec_alloc`/`vec_release`；`vec_alloc`/`vec_release` 直接收发 `*mut U8`，元素大小由 `sizeof` 给出，实测于 2026-12-04）改成方法：`vec_new/vec_push/vec_len` → `extend[T] Vec[T] { pub fn new(capacity: Int) -> Vec[T]; pub fn push(var self, value: T); pub fn len(self) -> Int }`，`fixtures/codegen/pass/vec_grow_container.ql` 同步改成方法形态并保留为回归夹具。
- 验收：`ql check --sync-interfaces stdlib` exit 0；`ql test stdlib` 全绿；`fixtures/codegen/pass/vec_grow_container.ql` 用 `v.push(1); v.len()` 跑出期望值；`stdlib/packages/array` 里 `vec_*` 自由函数**全部删除**（不许留两套 API——这是本文的目的本身）。

---

## 9. 非目标（写清楚，否则范围会涨）

1. **不做 type class / 约束求解**：`where` 子句今天基本不参与（`crates/ql-cli/src/dependency_generic_bridge.rs:135-145` 的 `supports_local_function_specialization` 里 `function.where_clause.is_empty()`（`:140`）几乎是特化的前提，实测于 2026-12-02），单态化一期**只替换类型参数**，不检查 bounds、不因为 bounds 失败而拒绝实例化。
2. **不做 trait object / 动态分发**：`docs/design/type-system.md:82-84` 已定「只有静态分发」。
3. **不做跨 crate 的实例化链接**：包间的泛型**自由函数**继续走现有 textual specialization（`crates/ql-cli/src/dependency_generic_bridge/`），单态化只在**一个 crate 的 MIR 内**发生。理由：跨 crate 需要「导出的实例化集合」成为一种新的链接工件（`.qi` 里放什么、链接器怎么去重），那是另一个设计。
4. **不做增量缓存**：每次 `ql build` 重新算实例化。实测基线里没有增量编译，单态化不引入缓存。
5. **不做方法自己的泛型参数 `fn m[U](self)`**（第 2–4 步）：它的实例化键需要 `method_args`，`MemberTarget::Method` 里今天没有位置放（只有 `item_id`/`method_index`）。第 5 步之后单独立项。
6. **不改 `extend` 的双写法**（`extend[T] X[T]` 与 `extend X[T]` 都留）：它有 `extend [T; N]` 的解析包袱，且两种写法都已实测可用。
7. **不引入「泛型方法重载」**：`docs/design/builtin-methods.md:1` 把「方法不能重载」列为独立差距，单态化不解决它。
8. **不动 `data` 关键字**（1.5）：迁移 stdlib 时改字段名即可。

---

## 10. 风险（按「静默错编译 > 编译失败 > 编译时间」排序）

| # | 风险 | 为什么是真的 | 缓解 |
| --- | --- | --- | --- |
| **R1** | **同一 LLVM 符号服务两个布局不同的实例化**——静默错编译，无诊断 | 已实测发生（1.3，`two_instantiations_one_method.ql` 一符号两调用），今天靠 `does not support receiver parameter type T` 挡住一个子集；第 3 步解禁后它就是活的 | 第 3 步就换 `collect_reachable_functions` 的 visited 键；第 4 步加 ABI 签名收敛断言；`ql mir` 打实例化后缀让它在调试输出里可见 |
| **R2** | **codegen 仍从 `typeck` 读未替换的类型**（4.1）——替换了 MIR 却漏了类型视图，结果是布局按旧类型算，跟着 R1 一起静默 | MIR `LocalDecl` 没有 `ty`，约 40 处 `typeck.expr_ty/local_ty` 是 codegen 的类型来源；漏一处就有一处按 `Vec[T]` 布局算 | 第 2 步就把查询口收成 `ty_of`/`local_ty` 两个 helper（**并加断言：实例化 body 里出现 `Ty::Generic` 或 `Ty::Unknown` 即 `internal bug`**） |
| **R3** | **递归类型崩溃从偶发变常态**：单态化让每个实例化都要布局，W1/W2/W3 的调用次数上升 | 今天不崩的多数文件只是因为没人绑定 recursive 值；第 2 步开始每个实例化都走一遍 `loadable_abi_layout` | 第 0 步先修（含按值无穷大诊断）；并把「`fixtures/` 全量 `ql build`」当每步回归 |
| R4 | 编译时间/IR 体积随实例化数增长 | `target` 侧没有缓存；每个实例化一份 body | 第 4 步的 ABI 签名去重已把「`T` 只出现在擦除位置」的实例化合回一份（这是绝大多数 stdlib 集合的情况）；先量后优化，不预先做缓存 |
| R5 | 错误信息退化 | 「`does not support parameter type T yet`」这类后端口吻的错误会变成「实例化后仍失败」的错，位置指向替换后的类型，用户看不懂 | 第 1 步先把 surface 类错误改成带 `help:` 的；第 3 步后新增的失败必须挂到**原泛型体**的 span 上（不是替换后的），并 note 出实例化参数 |

---

## 11. 未实测清单（不要当结论读）

- **2.2 W1/W2/W5 各自动贡献多少次崩溃**：只做了「最小复现 + 源码推断 + `RUST_MIN_STACK` 排除深度」。**没有**做到「把 W1 的 visited 加上然后看崩溃消失」这种逐条消元（需要改编译器，超出本次写权限）。因此「W1 是主凶」是**推断**，W5 是 const 路径的**次因**，W2/W3/W4 是被哪些探针真正走到**未逐条验证**。
- **`drop_generic_with_trait.ql` exit 0 的原因**：已补读 `.ll`——是「方法从未被发射」（`.ll` 里没有 `drop`），不是「glue 被优化掉」也不是「走了另一分支」。见第 6 节。**仍未实测**：真正的 drop glue（scope 退出自动调用）在实例化后长什么样。**2026-12-02 订正**：旧版写“今天 `CleanupKind` 只有 `Defer`，自动析构根本不发生”——**已过时**：`crates/ql-mir/src/scope.rs:34-45` 的 `CleanupKind` 有 `Defer` 与 `Drop` 两个变体，带 `impl Drop` 的局部在作用域退出时真的析构（`ramdon_tests/executable_examples/77_sync_destructors_run_at_scope_exit.ql` exit 42）；实例化后的 drop glue 长什么样仍未单独测过。
- **实例化的编译时间与 IR 体积**：没有量（没有实现）。
- **`ql ownership` / `ql borrowck` 在实例化 body 上的行为**：只做了「`analyze_borrowck` 在 MIR 之后」的源码事实核对，没有跑实例化后的借用检查。
- **`async` 方法 + 泛型**、**`unsafe` 方法 + 泛型**、**闭包捕获 `T`**：只核对了发射端的四处 `lower_llvm_type` 调用点（`crates/ql-codegen-llvm/src/emitter.rs:1159`、`:1186`、`:1229`、`:1441`），**没有探针**。
- **`.qi` 接口（`ql check --sync-interfaces`）在泛型 impl 方法上写出什么**：没测。
- **`ql test` 与 LSP 在实例化符号上的表现**：没测。
- **`impl[T] Drop for X[T]` 的 glue 是否已经正确生成**：未测（今天根本没有自动析构，见上一条）。
- **`where` 子句**：只核对了「它今天几乎不参与」的源码（`crates/ql-cli/src/dependency_generic_bridge.rs:135-146`），**没有探针**验证 `where T: Something` 在 impl 块上是否解析/是否被检查。

---

## 12. 探针索引（全部在 `target/mono-audit/probe/`）

| 组 | 文件 |
| --- | --- |
| 可用形态（1.1）| `vec_method_wanted`、`vec_len_ok`、`layout_invariant_only_bool`、`generic_impl_none_of_T_field`、`generic_impl_T_under_ptr_only`、`generic_impl_ptr_T_called`、`erasure_ptr_T_param`、`layout_variant_under_nested_struct`、`impl_generic_return_ok_concrete` |
| 拒绝形态（1.1 反例 / 1.2）| `box_T_field_int_method`、`layout_variant_two_fields`、`abi_collision_two_layouts`、`generic_impl_array_of_T_called`、`generic_impl_T_local`、`impl_two_params_partial`、`vec_push_called2`、`vec_push_param_T`、`impl_method_arr_param_generic`、`extend_generic_vec_T_param`、`extend_arr_len_only`、`extend_arr_int_len` |
| 一符号两实例化（1.3）| `two_instantiations_one_method` |
| surface（1.4 / 第 7 节）| `impl_generic_header`、`impl_generic_explicit`、`trait_impl_explicit_generic`、`trait_on_concrete_instantiation`、`drop_generic_with_trait`、`drop_concrete_with_trait`、`extend_generic_vec_len`、`extend_vec_implicit`、`extend_concrete_vec_len`、`extend_array_concrete`、`impl_concrete_instance_method`、`impl_concrete_two_instances`、`impl_generic_on_concrete_instance`、`impl_generic_unused_param`、`impl_nongeneric_on_generic_struct`、`overlap_generic_and_concrete_impl`、`two_generic_impls_same_type`、`method_generic_in_plain_impl`、`call_generic_method_generic_ret`、`generic_struct_expected_ty_only`、`call_generic_method_explicit_ctor` |
| 递归类型崩溃（第 2 节）| `rec_local_bind_only`、`recursive_local_literal_norebind`、`rec_bind_from_call`、`rec_const_no_bind`、`rec_literal_stmt_nobind`、`rec_call_with_literal`、`rec_ptr_local_bind`、`rec_ptr_struct_param_use`、`recursive_ptr_struct_plain`、`rec_generic_bind2`、`recursive_const_read`、`recursive_const_field_ptr`、`recursive_const_array`、`recursive_const_defined_noread`、`byvalue_cycle_bind`、`byvalue_cycle_checked`、`cyclic_by_value_reachable` |
| 特化边界（第 3 节）| `spec_control_plain_fn`、`spec_from_impl_method`、`spec_from_extend_method`、`spec_in_generic_impl_body`、`spec_in_impl_T_arg`、`spec_needs_method_body_key`、`spec_two_inst_in_one_body`、`spec_from_impl_concrete_generic_struct`、`impl_generic_calls_generic_free`、`free_generic_local_ok`、`free_generic_two_inst`、`free_generic_onecall` |
| 无关坑（1.5）| `field_named_data`、`field_named_values`、`field_named_first`、`one_field_inline`、`one_field_multiline_nocomma_notrail`、`arr_field_ok`、`var_self_writeback_concrete`、`var_self_writeback_local_field`、`var_self_through_field` |

复跑方式（PowerShell）：

```powershell
$env:CARGO_TARGET_DIR = "<repo>\target\mono-audit"
cargo build -p ql-cli
<repo>\target\mono-audit\debug\ql.exe run <repo>\target\mono-audit\probe\vec_push_called2.ql ; $LASTEXITCODE
```

---

## 13. 一句话契约

> `impl[T] X[T]` 的方法，按 **`(方法, 全部类型实参)`** 单态化成 MIR body；**每个 body 有且只有一个 ABI 签名**；签名相同者合并、不同者各得一个符号；`T` 只出现在指针后面的实现**因此天然只生成一份**。递归类型是**类型错误**，不是后端崩溃。

---

## 14. 落地进展：延迟实例化与泛型函数按调用点实例化（2026-12-05）

第 3 节选的「按 (泛型项, 具体类型实参) 单态化」已经落地到 `ql-codegen-llvm`，并且补上了当初没做到的「延迟实例化」那一层：

- **typeck 记录符号化实参**：`record_call_type_arguments`（`crates/ql-typeck/src/typing.rs`）不再因为 `Ty::Generic` 早退，而是把「实参里仍然是 `T`」的绑定原样记进 `TypeckResult::call_type_arguments`；只有 `Ty::Unknown`（实参类型根本没推出来）才放弃记录。调用结果类型在 typeck 里也按同一份绑定回填，所以 `fn outer[T](value: T) -> Int { let back: T = inner(wrapped); }` 的 `back` 是 `T` 而不是 `inner` 自己的 `U`。调用点既没有实参也推不出参数时，typeck 现在直接报 ``cannot infer type parameter `T` for this call``（数组长度参数是长度泛型限制，不在此列——长度参数走 `GenericBindings::lengths`，本轮保持原状）。
- **后端做替换 + 工作队列闭包**：`mono::function_instantiations` 先按 MIR body 的 `BodyOwner` 建调用点索引，再从非泛型函数体（以及每个 `impl[T]`/`extend[T]` 块的实例化）里播种具体实例化，然后 BFS：每发现一个新实例化，就用它的 substitutions 替换该函数体里调用点的 `type_arguments`，把新变具体的 callee 实例化入队。这样 `inner(wrapped)` 在 `outer` 的 `Int`/`Bool` 两份实例化里分别变成 `inner__inst_Int` / `inner__inst_Bool`。
- **渲染侧替换**：`infer_rvalue_type` 与 `render_rvalue` 在调 `signature_for_call` 前，先用当前函数签名的 `substitutions` 替换调用点的 `type_arguments`（`TypeInferenceContext` 新增 `substitutions` 字段）。
- **诊断而非崩溃**：`renderer.rs` 里 `signature_for_call(...).expect("callee signatures should exist")` 改成取不到签名就通过 `ModuleEmitter::report_renderer_diagnostic` 落一条 ``LLVM IR backend foundation could not pick an instantiation for this direct call`` 诊断，`emit()` 在 `render_module` 之后统一返回 `CodegenError`；渲染函数仍然不可失败，只是不再 panic。泛型函数**当值**用（没有调用点）由 `build_signature` / `infer_function_value_type` 继续拒绝，但只报一条 ``generic function `identity` can only be used as a call, not as a value``。
- **legacy 文本特化开关**：`QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION` 默认仍开启，服务跨包 `.qi` 的已签名特化；本地扫描不再进入泛型 `impl`/`extend` 块体（那里没有块类型实参可替换，旧行为会生成 `fn __ql_bridge_local_identity__generic_T[T](value: T)` 这种 T 没替换的副本）。开关关闭时 `p25_deferred`、`p39_impl_calls_generic`、`probe_6881` 都是 exit 0。

回归：`fixtures/codegen/pass/{nested_deferred_instantiation,generic_impl_method_body_instantiation,generic_function_calls_impl_method}.ql` 与同名 `.ll`（golden），`crates/ql-cli/tests/codegen_core_ir.rs` 的 `deferred_generic_instantiations_emit_one_body_per_enclosing_instantiation`；负例 `tests/codegen/fail/uninferable_generic_type_parameter_build.{ql,stderr}`（`cannot infer type parameter`）。
