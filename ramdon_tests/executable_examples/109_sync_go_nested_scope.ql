// 109：嵌套 nursery 的后进先出退出顺序。
//
// 每个 `scope` 都是一个独立 nursery；退出顺序是 LIFO，内层先 join 完再轮到
// 外层，最后是函数体自己的根 nursery。这里用嵌套尾值 + 语句式 go 覆盖全部
// enter/exit 配对。

fn mark(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let outer = scope {
        go mark(1);
        let inner = scope {
            go mark(2);
            go mark(3);
            5
        }
        go mark(4);
        inner
    }
    return outer
}
