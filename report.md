# stdlib 真实行为测试补强报告（task-301）

分支 `stdlibtests`（worktree `F:\qlang-wt\stdlibtests`），基线 main `eb40dab5`，commit `55103a4d`。
约束遵守：**零编译**（未执行 cargo/ql build/ql test，行为验证交由 tester）、只新增 `stdlib/packages/*/tests/*.ql`、未修改任何 src、确定性断言（无 sleep 型竞态）。

## 1. 方法

现有 21 个包共 31 个 `tests/*.ql`（约 6900 行），覆盖率远高于"只有 smoke"的假设。逐包读了 `src/lib.ql` 的 pub 导出清单与 tests 现有断言风格后，只补"现有 smoke 真正没覆盖到的语义"，不做凑数断言。缺口判断标准：该行为无任何测试触及，或现有测试只覆盖正常路径而不覆盖边界/所有权。

## 2. 缺口表

| 包 | 现有测试强度 | 本轮补强的真实缺口 | 新增文件 |
|---|---|---|---|
| atomic | smoke 覆盖 Int/Bool 的 load/store、fetch_add(seq_cst)、CAS 成功+失败、序常量 1/4、fence(seq_cst) | 序常量 0/2/3 值、AtomicPtr、raw 层 i64/u8/指针 API、`*_with` 显式序、fetch_add 旧值与负数、CAS 失败不得写入、fence 全序合法、页级 raw 分配释放 | `atomic_edges.ql` |
| chan | smoke 覆盖 cap2 FIFO、rendezvous、try_*、close 后 send=false、容量/len | 满缓冲 try_send=None、close 幂等（重复 close）、关闭后缓冲仍可收且 len 保留、U8 元素尺寸、多生产者 FIFO（S-05 就绪队列序）、capacity() 与 new(cap) 一致 | `chan_bounds.ql` |
| sync | smoke 覆盖 WaitGroup、Semaphore 初始 0 阻塞、Mutex 单竞争者、Once 顺序/完成后再调 | Mutex 三竞争者（主上下文持锁阻塞，逐个加锁，计数恰为 3）、Semaphore permit=0 时 try_acquire 失败且 available 归零、release 唤醒一个等待者、Once 并发下首执行恰好一次且后到者返回 false | `sync_contention.ql` |
| task | 仅 spawn_blocking 根/fiber 两个用例 + 重复 join_blocking | yield 是调度点、cancelled/cancel 只置位、detach 后任务仍运行、try_join 完成/未完成 Option 三态 | `task_lifecycle.ql` |
| string | smoke 542 行 + string_view 204 行，find/slice/trim/split/join/pad/replace 极深 | `adopt(block,bytes)` 堆块所有权转移、free_string 承接、二次释放被拒 | `string_adopt.ql` |
| strconv | smoke 272 行，format/parse 全错误码/u64/roundtrip | `parse_int_view`、`parse_int_radix_view` 与按值入口等价，Empty/Sign/Digit/Overflow/BadRadix 错误码经视图入口一致 | `strconv_views.ql` |
| out | smoke 179 行，write/write_line/write_bytes/print_int/bool/hex/Line | `write_view`/`write_line_view` 字节数、`print_line_int/bool/hex`、`print_line` 返回字节数、`Line.radix` 2/8 进制与非法进制十进制回退、`Line.byte`/`pad_to` 边界、`Line` Drop 恰好一次 | `printer_edges.ql` |
| io | smoke 965 行极深（IoError 码表/句柄/seek/64 位/非 ASCII 路径/Drop/AsyncFile 除 flush 外全部） | `AsyncFile.flush`：Ok(()) 成功语义、pending/size 不被破坏、flush+close 后字节完整落盘、只读句柄 flush 合法、后端标识 0/1 | `async_flush.ql` |

其余 13 个包（array/core/env/fs/hashmap/in/memory/mmio/option/result/test/thread/time）现有测试已覆盖其语义边界（fs/io 长路径、hashmap 碰撞/墓碑/增长、memory 释放门禁等均有专门文件），**本轮不新增**以免重复。

## 3. 新增统计

| 文件 | 行数 | 断言点 |
|---|---|---|
| `atomic/tests/atomic_edges.ql` | 198 | 34 |
| `chan/tests/chan_bounds.ql` | 130 | 26 |
| `sync/tests/sync_contention.ql` | 117 | 14 |
| `task/tests/task_lifecycle.ql` | 138 | 12 |
| `string/tests/string_adopt.ql` | 80 | 13 |
| `strconv/tests/strconv_views.ql` | 115 | 27 |
| `out/tests/printer_edges.ql` | 160 | 37 |
| `io/tests/async_flush.ql` | 158 | 13 |
| **合计** | **1096** | **176** |

patch：`F:\qlang-patches\stdlibtests\stdlibtests.patch`（LF，`git diff eb40dab5 HEAD` 生成，含本报告与 8 个新文件）。

## 4. tester 需要跑的命令

```powershell
cd F:\qlang-wt\stdlibtests
git log --oneline -1        # 期望 55103a4d
ql test stdlib
```

- 预期：原有 32 个用例 + 新增 8 个 = **40 个全部通过，退出码 0**。
- 若 `ql test` 支持按包过滤，可先单跑：`ql test stdlib atomic` 等（具体语法以 CLI 为准，不在此臆测）。
- 失败时：退出码非 0 由失败断言之和编码，测试内 `check_*` 逐条累加；请回报失败文件名与具体断言上下文（每行都有中文注释说明期望）。
- out 系测试会向 stdout 写内容，由 `ql test` 捕获，不影响判定；io/fs 系测试只在各包 `target/` 下写临时文件并在结束时清理。

## 5. 风险

1. **未在本地编译**（零编译约束）：语法/类型面靠对照现有测试惯用法规避（import 形式、`?` 传播、match 分支、`go`/`join`、`move self` 语义均取自仓内既有用例）。编译报错时优先检查 import 路径与泛型实例化。
2. `qlrt_io_flush` 对只读 AsyncFile 句柄的行为无任何既有测试依据（按 src 契约应为成功空操作）；若运行时返回错误，仅 `async_flush.ql` 失败。
3. `chan[U8]`、`AtomicPtr[U8]` 是仓内首次实例化（结构同已验证的 `chan[Int]`），若代码生成对 `U8` 元素有特殊限制会被暴露。
4. chan 多生产者、sync/task 的顺序性断言依赖文档承诺（S-05 FIFO 就绪队列、S-06 仅 join/yield/park 是调度点），非竞态猜测；不使用 sleep。
5. 并发类断言若在单核 CI 上偶尔顺序不同，属于文档承诺被破坏，应视为真实缺陷而非测试 flaky——请按缺陷回报而非放宽测试。

## 6. 疑似实现缺陷

**未发现。** 本轮读 src 未发现实现与文档冲突；所有不确定点（如 read 句柄 flush）已在风险中标出，等 tester 运行结果确认。