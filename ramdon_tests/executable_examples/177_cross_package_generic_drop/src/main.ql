// 跨包泛型 Drop：`Splat[T]` 的析构体只在依赖包的 `.qi` 里留下签名，消费方
// 必须镜像它的函数体；`Splat[Leaf]` 的 `Leaf` 字段也要按字段析构。两层都
// 生效时日志是 701（先 Leaf 的 1，再 Splat 的 7），否则就是静默泄漏。
use dep.leaf as leaf
use dep.splat as splat
use dep.stamp_of as stamp_of
use dep.Leaf as Leaf
use dep.Splat as Splat

fn scope(sink: *mut Int) -> Int {
    let value: Splat[Leaf] = splat(leaf(sink, 1), sink, 7)
    let stamp: Int = stamp_of(value)
    return stamp
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    let status: Int = scope(sink)
    if status != 7 {
        return 90 + status
    }
    if log != 701 {
        return 80
    }
    return 42
}
