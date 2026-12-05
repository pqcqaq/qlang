# stdlib-pipeline

一个**纯 Qlang**写的批处理流水线示例：读一份制表符分隔的销售记录，按 key
分组求和，把排好序的汇总写回文件。

程序里没有一行宿主语言代码——没有 Rust，没有脚本胶水，没有内联 C，也没有
`extern "c"` 声明。堆内存走的是 `std.memory`，渲染走的是 `std.out.Line`。
它想回答的问题是：**当前这套 Qlang 能不能写一个"无聊但真实"的程序？**

## 目录

| 路径 | 内容 |
| --- | --- |
| `qlang.toml` | 包清单：依赖 `std.string`、`std.io`、`std.option`、`std.memory`、`std.out` |
| `src/main.ql` | 全部程序逻辑，581 行 |
| `data/sales.tsv` | 输入数据，107 字节，LF 换行 |

## 运行

```powershell
cd <repo>
.\target\debug\ql.exe run examples\stdlib-pipeline
$LASTEXITCODE
```

预期：**退出码 42**，并生成 `target/examples/stdlib-pipeline/summary.tsv`。两级输出目录由
`ensure_dir` + `std.io.create_dir` 自己建，但**最上面的 `target/` 要已经存在**——`create_dir`
只建一层，缺 `target/` 时退出码是 7（`STATUS_OUTPUT_UNWRITABLE`，实测 2026-12-05；
`cargo build` 过一次的仓库自然就有）。

```text
# records: 7
# skipped: 5
# keys: 4
# total: 139
Gamma	100	1
alpha	15	2
beta	17	2
zeta	7	2
```

同一个输入连跑两次输出逐字节一致（用 `Get-FileHash` 对比过）。`ql run` 不打印
`main` 的返回值，所以退出码是唯一的结果通道——每个失败分支有自己的号：

| 退出码 | 含义 |
| --- | --- |
| 42 | 成功 |
| 1 | 输入文件读不出来 |
| 2 | 输入是空文件 |
| 3 | 输出目录建不出来 |
| 4 | 不同的 key 超过 64 个（表满） |
| 6 | 汇总超出 4 KiB 的渲染预算 |
| 7 | 写出字节数与渲染长度不符 |
| 91 / 92 / 93 | 自检失败：per-key 总额 / 计数 / key 数与扫描时记录的对不上 |

`ql run` 用的是 debug profile，构建完直接跑。上面 1（输入文件改名让它读不到）、2
（输入清空成 0 字节）、4（喂 80 个不同 key）、6（用 64 个 60 字节的 key 把
汇总撑过 `OUTPUT_BUDGET`）四个分支都实测触发过；3 和 7 是防御性分支，没有实际
构造出来。重写后又逐条重测过一遍（`target/probe/evidence.py` 会打印每一条）：1 / 2 /
4 / 6 全部一致，42 的成功输出 SHA-256 与重写前**逐字节相同**；另外 CRLF 输入、
末尾无换行的输入也各自重测过一次，输出同样逐字节相同。

## 程序做了什么

`data/sales.tsv` 每行是 `key<TAB>amount[<TAB>其余字段…]`：

```text
zeta	7
# a comment line
alpha	10
beta	 20 
alpha	5

missing-tab
	99
bad-amount	xx
beta	-3
zeta	0
Gamma	100
```

这一段里的 12 行覆盖了程序要容忍的全部形状：`#` 注释行、空行、值前后带空格、
缺制表符、空 key、非数字金额、负数金额、大小写不同的 key、尾随的第三个字段。
结果是接受 7 条、跳过 5 条。

流水线本身按顺序做六件事：

1. **读**——`std.io.read_file` 回 `Result[String, IoError]`：`Ok` 里的 `String`
   长度就是字节数，`Err` 交给 `main` 变成 `STATUS_INPUT_UNREADABLE`。空文件单独
   识别，不当作错误。
2. **切行**——`find_byte` 找 `\n`；没有 `\n` 的末行用文本长度收尾，所以
   末尾没有换行的文件照样正确（实测过）。`\r`（CRLF 文件）和行尾空格由
   `trim_right` 剪掉，同一份数据 CRLF / LF 两种输入的输出完全相同（实测过）。
3. **解析**——`parse_int` 容忍前导空格、可选负号、尾随空格，并且拒绝溢出：
   它在乘十之前先和 `(limit - digit) / 10` 比，所以不会先在 `Int` 里溢出
   再判错。
4. **分组**——64 槽的开放寻址表，线性探测，`Slot.key_start` / `key_len` 是
   指向源文本的**字节区间**而不是拷贝，所以每条记录零分配。表本身是
   `memory.alloc_zeroed_bytes(TABLE_SLOTS, sizeof(Slot))` 分配的一块**清零**堆区，
   所以没被写过的槽读出来就是 `used: false`，不需要单独的 `memset`。
5. **排序**——选择排序，就地，不分配；比较走 `compare_range`，逐字节，所以
   顺序是按字节序（`Gamma` 在 `alpha` 前面）。`order` 数组是
   `memory.alloc_bytes(TABLE_SLOTS * sizeof(Int))` 的一块 `Int`，用
   `memory.read` / `memory.write` 读写。
6. **渲染**——`std.out.Line` 自己增长缓冲：`line.text` 追加一段文本、
   `line.number` 追加十进制、`line.byte` 追加一个字节，`line.finish()` 把
   渲染好的 `String` 交出来（所有权转移给调用方，所以最后仍由 `main` 用
   `free_string` 释放）。key 用 `String.slice` 取一份拷贝追加进去，用完立刻
   `free_string`。

中间还有一道**自检**：`accounting_status` 重新遍历表，把 per-key 的总额、计数、
key 数与扫描时累加的值比一遍。它不改变输出，只决定退出码——一次分组写错会表现
成 91/92/93 而不是悄悄写出一份错汇总。

## 用到的标准库

| 包 | 用到的 | 为什么 |
| --- | --- | --- |
| `std.io` | `read_file` / `write_file` / `create_dir` / `exists` / `free_string` | 文件系统与 `String` 的释放 |
| `std.memory` | `alloc_bytes` / `alloc_zeroed_bytes` / `release_bytes` / `read` / `write` | 槽表与 `order` 数组 |
| `std.out` | `Line` / `line_new` | 汇总的渲染缓冲 |
| `std.string` | `String.{len, slice}` | 字节下标与 key 的切片 |
| `std.option` | `Option` | `std.out.Line` 的接口里有 `Option[Int]` |

依赖集的公开函数按**原符号名**导入，两个包导出同名函数时的处理已经不再是
"直接失败"：`std.array` 与 `std.string` 都导出 `len`，同时带上这两个依赖、并用
`use std.array.len` + `use std.string.String.{len}` 分别导入，`ql check` 和
`ql run` 都能过（实测 2026-12-05）。仍然不能做的是"两个同名**裸**函数一起当值
用"——`use std.array.len` + `use std.string.len` 之后调 `len(text)` 会炸在
`LLVM IR backend foundation does not support imported value lowering yet`。所以本程序
一律走 `String.{len, slice}` 的成员调用，而不是裸 `len(...)`。

上一版"不能依赖 `std.memory`（会和 `std.string` 撞 `at`）"的结论已经不成立：
`std.memory` 只导出 `alloc*` / `release*` / `read` / `write` / `box_*` /
`block_*`，没有 `at`；而 `memory.alloc_bytes(...)` 这种经**模块别名**的调用确实
可用——这是本次重写的主要收益。

## 绕开的语言限制

写在今天（2026-12-05 重写后）还**真实存在**的限制。上一版里靠绕过去解决的
那些（`byte_of` 手写取字节、`extern "c"` 手包 `malloc` / `free` / `memset`、
`SLOT_BYTES = 64` 手算步长、`let released: Int = free(x)` 假绑定、无提前退出
的循环形状、结构体字面量里不能写 `none`）现在都已经不需要了，见「这次重写删掉了
什么」。

1. **`unsafe { *p } as Int` 仍然不行**——`as` 直接跟在块表达式后面报
   `expected expression`。要先 `let b: U8 = unsafe { *p }`，再 `b as Int`。
   所以本程序的指针解引用都走 `memory.read` / `memory.write`，而不是裸 `*p`。
2. **指针偏移仍然要 `unsafe`**：`table + index` 必须包在 `unsafe` 块里。
   `memory.read` / `memory.write` 的类型参数**不能显式写**——`memory.read[Slot](p)`
   会报 `unresolved value `Slot``，只能靠指针的 `*mut Slot` 类型**推断**出来。
3. **`memory` 的泛型入口跨包不可用**（本次实测到的新缺陷，已报给编译器）：
   `use std.memory as memory` 之后调 `memory.alloc_zeroed[Slot](64)` /
   `memory.alloc[Int](4)` / `memory.release[Slot]` 系列会炸在后端：
   ```text
   error: LLVM IR backend foundation does not support imported value lowering yet:
          `std.memory` has no declaration in this module
   ```
   所以本程序不碰 `alloc[T]` / `alloc_zeroed[T]` / `release[T]`，改用**不需要
   类型参数**的字节接口 `alloc_bytes` / `alloc_zeroed_bytes` / `release_bytes`，
   再 `as *mut Slot` 强转。这不是绕语言限制，是本程序能编译的唯一写法。
4. **`std.out` 的消费方必须自己 `use std.option.Option as Option`**：少这一行
   时，`std.out.Line::write_out_line` 的桥接声明 `... -> Option[Int]` 解析不了，
   整个 `extend String` 的桥接集合跟着被丢掉，而错误**报在别处**——表现为
   `unknown member `len` on type `String`` / `unknown member `slice``，看着像
   `std.string` 的问题。最小复现（`target/probe6`，依赖只要 `std.string` +
   `std.out`，源码里**一次都不提 `Option`**、也不 import 它）：
   ```text
   error: target/probe6/src/main.ql:6:12: unknown member `len` on type `String`
         let text: String = "abcd"
   ```
   把 `std.option` 加进 `[dependencies]` **不解**；只有 `use std.option.Option
   as Option` 加进源码才解。而这条依赖本身是**隐式**的（`std.out` 自己的
   manifest 里就有 `std.option`），所以 `ql`/`ql check` 的报错完全没提对东西。
5. **`if` 当表达式用时两个分支类型必须一致**：`let v: Int = if c { 1 } else { true }`
   报 `if branches must produce a consistent type, found `Int` and `Bool``。但
   **语句位置**的 `if` / `else` 已经不管这个了（`if c { x = 1 } else { y = true }`
   能编译，空 `else` 也能编译），加上 **`break` / `continue` 可用**，所以"在循环里
   判断并提前跳出"现在能正常写：`trim_right` 就是内层直接 `break`（上一版为此
   写成了"无提前退出"的形状）。
6. **`main` 没有打印**。没有 `println` / `eprintln`，`ql run` 也不回显返回值。
   于是退出码成了唯一通道，每个失败都用不同的号（见上面的表），自检失败就用
   90 段的值。
7. **`String` 不能就地切片**。`std.string.slice` 存在但会**分配**一份拷贝，
   用完要 `free_string`。（上一版为了不分配，key 是逐字节 `out_push` 出去的；
   现在直接 slice + 立刻释放，代码短了很多。）
8. **单文件构建里 `len` 不是自带的**：`text.len()` 需要
   `use std.string.String.{len}`，否则报 `unknown member `len` on type `String``。
   `slice` 同理。

## 这次重写删掉了什么

上一版（2026-12-02 写的 `main.ql`，`git show 52d9567e:` 出来是 824 行：
72 空白行、112 注释行、640 行真代码）为了绕过当时的语言限制而手写的东西，
逐条换成了今天的语言 / 标准库（现在 580 行）：

| 上一版的手写物 | 现在 |
| --- | --- |
| `byte_of(text, i)`：`String.byte_at` 回 `Option[Int]`，再手写 collapse | `text[i]` 直接给 `Int`（`0..=255`） |
| `extern "c" { malloc / free / memset }` + `allocate` / `release` / `clear_block` | `use std.memory as memory` + `memory.alloc_bytes` / `alloc_zeroed_bytes` / `release_bytes` |
| `SLOT_BYTES = 64` 手猜的结构体步长（`Slot` 实际 40 字节；旧代码分配并清零了 64 × 64 = 4096 字节，其中只有 64 × 40 = 2560 字节真的被用到） | `sizeof(Slot)` 当元素大小：`alloc_zeroed_bytes(TABLE_SLOTS, sizeof(Slot))`，分配大小与元素跨步同一个表达式，猜错的可能没有了 |
| `let released: Int = free_string(x)` 这种假绑定（`Void` 调用不能当语句） | 裸语句 `free_string(x)` / `memory.release_bytes(x)` |
| 固定 4 KiB 的 `Out` 字节池 + `out_decimal` 手写十进制 | `std.out.Line`：`line.text` / `line.number` / `line.byte` / `line.finish` |
| `string_from_block`：手改 `String` 的字段把一个堆块认成 `String` | `String.slice` 取拷贝（或 `std.string.adopt` 接管堆块） |
| `trim_right` / 排序 / 行扫描改写成"无提前退出"形状 | 正常 `break` 的循环 |
| `let table: *mut Slot = none` 之类先绑空指针 | 结构体字面量里可以直接写 `none` |

**退出码 6 的语义变了一点点**（唯一的行为差异，输出逐字节不变）：上一版
`STATUS_OUTPUT_SHORT` 是渲染缓冲真的写满了（`Out` 的 4 KiB 字节池，`out_finish`
用 `-1` 长度报告溢出）；现在 `std.out.Line` 会自己增长，不会写满，所以这一条
变成了 `render_summary` 返回长度与 `OUTPUT_BUDGET` 的**预算检查**——分支还在、还
可达（实测：64 个 60 字节 key → 退出码 6），只是不再由分配器报出来。这是本次
重写唯一没有做到"逐条等价"的点，写在这里而不是藏起来。

## 和 `stdlib` 里其它示例的分工

`stdlib/examples/starter/` 是 `ql test` 的冒烟素材，一个函数把所有公开 API 串一遍；
这个示例相反：一个**能跑出文件**的完整程序，用到的 API 有限但都很"实在"
（`read_file` / `write_file` / `create_dir` / `exists` / `free_string` / `len` /
`slice` / `Line` / `memory`），其余全是在语言层手写的**算法**（哈希表、选择排序、
容忍式解析），而不是绕语言限制的胶水。两者不重叠。
