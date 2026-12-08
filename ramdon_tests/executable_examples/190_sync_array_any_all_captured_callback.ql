// S1：捕获标量 / 定长数组的闭包作为 `std.array.any` / `std.array.all` 的同步
// 回调。`any` 命中即停、`all` 失败即停；短路本身不改变判定结果，所以把「不该
// 被访问的尾部元素」做成 poison：正确短路时程序一路走到 42，漏掉短路时判定
// 函数会对 poison 元素调用 `exit`，以确定性的非 42 退出码暴露问题。
//
// 为什么用 poison 而不是计数器：闭包只能捕获 copy-like 值（标量、定长数组），
// HEAD 的闭包 env 只接受 copy-like 值 / `String` / task handle，指针与 `var`
// 局部会被借用检查直接拒绝（crates/ql-borrowck/src/analyze.rs:3639-3678），
// 所以闭包体没有别的可观测副作用通道。
//
// 裸单文件不能 `use std.array.{any, all}`（单文件 `ql build` 拒绝 imported
// value lowering，见 166 的说明），所以两个泛型函数体原样内联自
// `stdlib/packages/array/src/lib.ql:63-79`；本例子钉住的正是它们在 HEAD 上的
// 真实行为：泛型数组参数 + `(T) -> Bool` 回调，回调是捕获 copy-like 值的闭包。
//
// Exit codes: 42 on success, one distinct code per failed assertion; a violated
// short-circuit exits through the poison element's value instead.
//
// S1: closures capturing a scalar and a fixed array are passed as the sync
// callbacks of `std.array.any` / `std.array.all`. `any` stops at the first hit
// and `all` at the first miss; since short-circuiting changes no verdict, the
// element that must not be visited is made a poison: a correct short-circuit
// runs to 42, while a violated one calls `exit` on the poison element and
// exposes itself through a deterministic non-42 code. A counter cannot be used
// here: HEAD closures may only capture copy-like values / `String` / task
// handles (pointers and `var` locals are rejected, see crates/ql-borrowck/src/
// analyze.rs:3639-3678), so the callback body has no other observable side
// effect. Both generic bodies are inlined verbatim from
// `stdlib/packages/array/src/lib.ql:63-79` because a bare single file cannot
// import package values.

extern "c" fn exit(code: Int) -> Never

fn any[T, N](values: [T; N], matches: (T) -> Bool) -> Bool {
    for value in values {
        if matches(value) {
            return true
        }
    }
    return false
}

fn all[T, N](values: [T; N], matches: (T) -> Bool) -> Bool {
    for value in values {
        if !matches(value) {
            return false
        }
    }
    return true
}

// `any` 的判定：命中 `stop_at` 立即返回 true；若判定真的落到 poison 元素上
// （说明命中之后没有短路），用 exit(poison) 暴露。
fn any_probe(x: Int, stop_at: Int, poison: Int) -> Bool {
    if x == stop_at {
        return true
    }
    if x == poison {
        exit(poison)
    }
    return false
}

// `all` 的判定：`fail_at` 立即返回 false；漏掉失败后的短路会访问到 poison 元素。
fn all_probe(x: Int, fail_at: Int, poison: Int) -> Bool {
    if x == fail_at {
        return false
    }
    if x == poison {
        exit(poison)
    }
    return true
}

// 捕获定长数组的 `any` 判定：`wanted[1]` 是命中值，`wanted[0]` 是 poison。
fn any_probe_array(x: Int, wanted: [Int; 2]) -> Bool {
    if x == wanted[1] {
        return true
    }
    if x == wanted[0] {
        exit(wanted[0])
    }
    return false
}

fn main() -> Int {
    // 捕获标量：any 在第一个元素 3 命中；第二个元素 2 是 poison，只有漏掉
    // 短路时它才会被判定。
    let stop_at: Int = 3
    let poison: Int = 2
    let values: [Int; 3] = [3, 2, 9]
    let hit = any(values, (x: Int) => any_probe(x, stop_at, poison))
    if !hit {
        return 1
    }

    // 捕获定长数组：any 在第二个元素 5 命中；第三个元素 9 是 poison。
    let wanted: [Int; 2] = [9, 5]
    let probes: [Int; 3] = [1, 5, 9]
    let found = any(probes, (x: Int) => any_probe_array(x, wanted))
    if !found {
        return 2
    }

    // 捕获标量：all 在第二个元素 3 判定失败即停；第三个元素 7 是 poison。
    let fail_at: Int = 3
    let late: Int = 7
    let ordered: [Int; 3] = [1, 3, 7]
    let accepted = all(ordered, (x: Int) => all_probe(x, fail_at, late))
    if accepted {
        return 3
    }

    // 全不命中的 any：三个元素都必须看过，结果仍是 false。
    let never: Int = 5
    let scanned: [Int; 3] = [1, 4, 7]
    let missing = any(scanned, (x: Int) => x == never)
    if missing {
        return 4
    }

    // 全通过的 all：三个元素都必须看过，结果仍是 true。
    let beyond: Int = 5
    let cleared: [Int; 3] = [1, 4, 7]
    let passed = all(cleared, (x: Int) => x != beyond)
    if !passed {
        return 5
    }

    return 42
}
