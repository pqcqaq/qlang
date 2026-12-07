# examples.discard-report

M6b1（被丢弃的临时值在丢弃点析构）的包模式样例。它依赖 `std.array`、`std.core`、
`std.option`，用 `static DROPS` 记录析构次数，并以退出码（10）报告结果。

```console
$ ql check examples/discard-report
$ ql run examples/discard-report; echo $?
10
```

- 本地自由函数 `make()` 的结果可证明「本处新建」→ 四种丢弃形状各析构一次。
- `&self` 方法 `card.peek()` 的结果不析构：它可能是调用方仍持有的值的按位复制。
- `Vec.get`（借用视图）/ `Vec.pop` 是跨包 bridge 泛型特化，函数体在本包不可见，安全闸一律排除。
