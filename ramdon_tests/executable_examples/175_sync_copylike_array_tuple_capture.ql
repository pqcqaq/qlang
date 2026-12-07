// P2b2a：定长数组与元组只要元素是 copy-like，就是 copy-like 捕获：env 里按
// 位复制整块值，读取时从 env 拷回。数组捕获读下标、元组捕获整体拷出后解构，
// `move` 闭包走同一条按值复制路径；三条通道都是 42。
//
// P2b2a: fixed arrays and tuples of copy-like elements are copy-like captures;
// the whole value is copied bitwise into the env and copied back on read. One
// closure reads an array index, another copies a captured tuple out whole, and
// a `move` closure takes the same by-value path. Every channel is 42.

fn sum_pair(p: (Int, Int)) -> Int {
    return match p { (lo, hi) => lo + hi }
}

fn main() -> Int {
    // 定长数组捕获：`values` 整块进 env，闭包里按下标取第二个元素。
    let values: [Int; 2] = [40, 2]
    let f = (x: Int) => x + values[1]
    if f(40) != 42 {
        return 1
    }

    // 元组捕获：非 `move` 闭包把捕获的元组整体拷出，再交给普通函数解构。
    let pair = (38, 4)
    let g = () => pair
    let copied = g()
    if sum_pair(copied) != 42 {
        return 2
    }

    // `move` 闭包捕获 copy-like 元组：MIR 允许按值复制进 env。
    let m = move () => pair
    let moved = m()
    if sum_pair(moved) != 42 {
        return 3
    }

    return 42
}
