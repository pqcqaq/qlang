# stdlib-pipeline

一个**纯 Qlang**写的批处理流水线示例：读一份制表符分隔的销售记录，按 key
分组求和，把排好序的汇总写回文件。

除 `extern "c"` 声明的三个 C 函数（`malloc` / `free` / `memset`）之外，程序里
没有一行宿主语言代码——没有 Rust，没有脚本胶水，没有内联 C。它想回答的问题是：
**当前这套 Qlang 能不能写一个"无聊但真实"的程序？**

答案是能，但要用下面「绕开的语言限制」一节记的那些形状去写。

## 目录

| 路径 | 内容 |
| --- | --- |
| `qlang.toml` | 包清单：依赖 `std.string` 与 `std.io` |
| `src/main.ql` | 全部程序逻辑，793 行 |
| `data/sales.tsv` | 输入数据，107 字节，LF 换行 |

## 运行

```powershell
cd <repo>
.\target\debug\ql.exe run examples\stdlib-pipeline
$LASTEXITCODE
```

预期：**退出码 42**，并生成 `target/examples/stdlib-pipeline/summary.tsv`。输出目录要先建好：
程序不会自己建目录，缺 `target/examples/stdlib-pipeline/` 时退出码是 7（`STATUS_OUTPUT_UNWRITABLE`，实测 2026-12-02）。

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
| 6 | 汇总超出 4 KiB 渲染缓冲 |
| 7 | 写出字节数与渲染长度不符 |
| 91 / 92 / 93 | 自检失败：per-key 总额 / 计数 / key 数与扫描时记录的对不上 |

`ql run` 用的是 debug profile，构建完直接跑。上面 1（输入文件改名让它读不到）、2
（输入清空成 0 字节）、4（喂 80 个不同 key）、6（把 `OUTPUT_CAPACITY` 临时
改成 8）四个分支都实测触发过；3 和 7 是防御性分支，没有实际构造出来。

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
   末尾没有换行的文件照样正确。`\r`（CRLF 文件）和行尾空格由 `trim_right`
   剪掉，同一份数据 CRLF / LF 两种输入的输出完全相同（实测过）。
3. **解析**——`parse_int` 容忍前导空格、可选负号、尾随空格，并且拒绝溢出：
   它在乘十之前先和 `(limit - digit) / 10` 比，所以不会先在 `Int` 里溢出
   再判错。
4. **分组**——64 槽的开放寻址表，线性探测，`Slot.key_start` / `key_len` 是
   指向源文本的**字节区间**而不是拷贝，所以每条记录零分配。
5. **排序**——选择排序，就地，不分配；比较走 `compare_range`，逐字节，所以
   顺序是按字节序（`Gamma` 在 `alpha` 前面）。
6. **渲染**——`Out` 是一个固定 4 KiB 的字节池，`out_decimal` 直接从最高位
   写十进制，不需要反向缓冲；最后 `write_file` 落盘，`free_string` 交还所有
   堆块。

中间还有一道**自检**：`accounting_status` 重新遍历表，把 per-key 的总额、计数、
key 数与扫描时累加的值比一遍。它不改变输出，只决定退出码——一次分组写错会表现
成 91/92/93 而不是悄悄写出一份错汇总。

## 依赖集：为什么是 `std.string` + `std.io`

包依赖的公开函数按**原符号名**导入，所以两个包的导出名一撞就直接失败。实测：

```text
error: `ql run` found conflicting direct dependency public function imports for `len`
note: first package: `std.array`
note: conflicting package: `std.string`
hint: rename one import (`use dep.describe as other_name`) so each package gets its own local name, or call through a module alias (`use dep as name`)
```

`std.array` 与 `std.string` 都导出 `len` / `is_empty` / `contains` / `index_of`，
`std.array.at` 又与 `std.memory.at` 同名。于是可选集合很小：`std.string`（`len`、
`byte_at`）与 `std.io`（`read_file`、`write_file`、`create_dir`、`exists`、
`free_string`）的导出名完全不相交，这就是最终的两个依赖。

代价是**不能依赖 `std.memory`**（它会和 `std.string` 撞 `at`），所以本模块
自己用 `extern "c"` 声明 `malloc` / `free` / `memset`，再包出 `allocate` /
`release` / `clear_block`。`std.core` 也不必依赖——这个程序里一个 `clamp` 都用不上。

## 绕开的语言限制

写这个程序的过程中真的踩到的，按踩到的顺序：

1. **没有 `sizeof`，结构体大小只能估**。表是 `*mut U8` 分配、按 `Slot` 强转
   读写的，步长写成常量 `SLOT_BYTES = 64`。一开始按 32 字节算，`Slot` 实际
   40 字节（4×`Int` + 1×`Bool` 带填充），于是只清零了 2560 字节里的 2048，
   表尾的 `used` 读到了未初始化的堆——表现为自检失败。教训：**任何按固定步长
   手动算的结构体表，必须整体清零，并且步长要放宽**。
2. **`free` 这类返回 `Void` 的调用不能当语句用**。`unsafe { free(p); }` 在
   语句位置报 `expected `fn` after item modifier`。所有释放走 `release()` 包一层，
   返回一个可绑定的 `Int`。
3. **`if` / `else` 的两个分支类型必须一致**。`if c { x = 1 } else { y = true }`
   报 `if branches must produce a consistent type, found `Int` and `Bool`；而
   `if c { … } else { }`（空 else）报 `found `Bool` and `Void``。所以
   "在循环里判断并提前跳出" 很难写：`while` 体里所有 `if` 必须是**语句块**
   （只有赋值调用，不产生值）。这个程序因此把三处逻辑改成了**无提前退出**的形状：
   * `trim_right` 走完全程、用 `padding` 标志决定是否倒退；
   * 排序用选择排序而不是插入排序（内层循环没有 break）；
   * 行扫描用 `cursor = end + 1` 单向前进，靠 `cursor < width` 收尾。
4. **`unsafe { *p } as Int` 不行**——`as` 直接跟在块表达式后面报
   `expected expression`。要先 `let b: U8 = unsafe { *p }`，再 `b as Int`。
5. ~~**跨包不能返回 `Option[T]` / `Result[T, E]`**~~——**这条是错的，已实测推翻**：
   带 `[dependencies]` 里写 `"std.result"` 的包可以返回 `Result[String, IoError]`，
   也可以跨包 `?` 和 `match`（本例子的 `read_file` 现在就是）。所以可失败路径走
   库的 `Result`，只有**本程序自己的退出码**还留在 `Int` 上。
6. **`main` 没有打印**。没有 `println` / `eprintln`，`ql run` 也不回显返回值。
   于是退出码成了唯一通道，每个失败都用不同的号（见上面的表），自检失败就用
   90 段的值。
7. **数组 / 结构体字面量里不能写 `none`**。`let table: *mut Slot = none` 这种
   空指针只能先绑成变量再用；`string_from_block` 的失败分支因此先 `let nothing:
   *mut U8 = none` 再传进去。
8. **`String` 不能就地切片**。`std.string.slice` 存在但会分配一份拷贝，所以
   渲染 key 时是逐字节 `out_push` 出去的，而不是 slice 出 key 再 append。

## 和 `stdlib` 里其它示例的分工

`stdlib/examples/starter/` 是 `ql test` 的冒烟素材，一个函数把所有公开 API 串一遍；
这个示例相反：一个**能跑出文件**的完整程序，用到的 API 反而很少
（`read_file` / `write_file` / `create_dir` / `exists` / `free_string` / `len` /
`byte_at`），其余全是在语言层手写的。两者不重叠。
