# 并发模型

## 目标

结论：目标是默认无数据竞争、语法简单、能写服务端与并行任务，且异步语义可解释。

## 结构化并发优先

结论：只落地四个构造，其余仍是设计。

已落地：

- `async fn`：`async fn main() -> Int` 可用，返回值即退出码
- `await`：只接受任务句柄操作数
- `spawn`：只接受 `async fn` 调用或返回任务句柄的 helper
- `for await`：只在 `async fn` 内合法

未实现：`async let`（解析报 `expected expression`）、`select`（报 ``unresolved type `select` ``，无此语法）、`timeout`、`cancel`。

设计原则不变：任务的创建、等待、取消与错误传播都要有明确宿主作用域。

## 发送性和共享性

结论：`Send` / `Sync` 是设计方向，语言与类型检查器里都还没有。

目标是可跨任务传递的类型自动满足 `Send`，可并发只读的类型满足 `Sync`，能力 trait 自动推导并允许显式标注。

现状：`crates/ql-typeck` 与 `crates/ql-lexer` 里没有 `Send` / `Sync` 名字，标准库也没有对应 trait。跨任务传递目前不做线程安全校验。

## actor 作为高层模型

结论：actor 是设计方向，语言与标准库都没有实现。

设计意图是让 actor 留在标准库与运行时，不做核心语法。理由有三点：

- actor 适合 I/O 与状态机密集场景
- 它能替代共享可变状态
- API 可持续演进，不被语法锁死

语言层需要提供隔离边界、消息类型检查与可取消任务模型。这三项都未实现。

## 执行器策略

结论：编译器只做 lowering，不绑定唯一 runtime，这条已按契约落地。

- `crates/ql-runtime` 定义 ABI 契约：`RuntimeCapability` 与六个 `qlrt_*` 钩子
- 生成代码在模块内合成最小 `qlrt_*` 支持：`qlrt_async_frame_alloc`、`qlrt_async_task_create`、`qlrt_executor_spawn`、`qlrt_task_await`、`qlrt_task_result_release`、`qlrt_async_iter_next`
- 运行时实现是 `InlineExecutor` 与 `ReadyJoinHandle`：单线程立即执行
- 没有 polling 循环、取消与调度提示，`qlrt_async_iter_next` 协议标注为尚未冻结

因此“可替换执行器”现在是接口形态，不是可用的多执行器生态。

## 并发错误处理

结论：设计目标是让并发错误与 `Result` 统一，尚未实现。

- 子任务失败向上传播
- 聚合任务收集多个失败
- 取消是受控状态，不是异常副作用

现状：`await` 只取结果值，没有失败通道；取消钩子不存在。

## P0 与 P1 边界

结论：P0 清单里只有三项落地。

### P0

`async fn`、`await`、`spawn` 已落地。`select`、`Send` / `Sync` 基础检查未实现。

### P1

actor 标准库、structured cancellation、tracing 都未实现。async stream 只有 `for await` 语法，流协议未冻结。

### P2

分布式 actor、effect-aware scheduler hints、更细粒度的并发静态分析。

第一阶段不追求完整并发模型，但要提前固定语义边界。能力边界见[当前支持基线](/roadmap/current-supported-surface)。

async 是进行中的最小子集，不是成熟运行时。`crates/ql-runtime` 只有 ABI 契约与单线程实现。
