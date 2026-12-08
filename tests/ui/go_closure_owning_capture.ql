// S2 负例：跨 fiber 只允许 `move` 闭包，且只允许 copy-like 捕获。
// `tag` 是 String（owning 捕获），既违反 `move` 闭包的捕获限制，也按 G1 在
// `go` 逃逸点被拒绝：任务帧只复制 copy-like 值，没有闭包环境的 drop glue。
//
// S2 negative fixture: `go` accepts callable values only as `move` closures
// over copy-like captures. `tag` is a `String` (an owning capture), so it is
// rejected both by the `move` capture rule and by the G1 escape rule.

fn main() -> Int {
    let tag: String = "p2a"
    let handle = go (move () => if tag == "p2a" { 42 } else { 0 })()
    return handle.join()
}
