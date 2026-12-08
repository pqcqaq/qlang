// S1：hashmap 的回调面。`std.hashmap.HashMap.new(capacity, hash_key, keys_equal,
// release_key, release_value)` 的五个实参里有四个是回调，它们被存进 handle
// 结构体、之后在查找 / 重哈希 / 释放时被调用（`stdlib/packages/hashmap/src/
// lib.ql:1254-1270` 是字段与 `new`，调用点见 :1390 与 :1414）。可 import 的
// `HashMap[K, V]` 只存在于包里，裸单文件不能 `use` 它；这里按同一形状内联一个
// 镜像 `CallbackTable`：相同的四个回调字段、相同的五参 `new`、相同的 capacity
// 规则（下限 8，向上取 2 的幂；超大容量守卫省略），键值类型固定为 Int。
// 它钉住的是：捕获标量的闭包可以作为这四类 hook 传进来、被存进结构体
// 的函数类型字段、再通过 `&self` 方法调用，且 `new` 返回的 handle 与真实
// HashMap 一样从 length = 0 起算容量。
//
// 注意：真正的 `HashMap[K, V]` 是泛型的，把闭包传给它的 `(K) -> Int` 钩子还涉及
// 泛型实例化下的函数类型替换；本例子没有覆盖这条组合（裸文件无法 import），
// 记录为缺口。
//
// Exit codes: 42 on success, one distinct code per failed assertion.
//
// S1: the hashmap callback surface. `std.hashmap.HashMap.new(capacity, hash_key,
// keys_equal, release_key, release_value)` takes four callbacks that the handle
// stores and later invokes while probing, rehashing and releasing
// (`stdlib/packages/hashmap/src/lib.ql:1254-1270` for the fields and `new`;
// call sites at :1390 and :1414). The importable `HashMap[K, V]` exists only
// inside its package, so this bare single file inlines a mirror
// `CallbackTable`: the same four callback fields, the same five parameter `new`,
// and the same capacity rules (floor 8, round up to a power of two; the
// oversized-capacity guard is omitted), with Int keys and values. It pins that
// capturing closures can be passed as all four hooks, stored in a struct's
// function-typed fields, and invoked through `&self` methods. The real
// `HashMap[K, V]` is generic, so passing closures to its `(K) -> Int` hooks
// under generic instantiation is not covered here and is recorded as a gap.

struct CallbackTable {
    length: Int,
    slots: Int,
    hash_key: (Int) -> Int,
    keys_equal: (Int, Int) -> Bool,
    release_key: (Int) -> Int,
    release_value: (Int) -> Int,
}

impl CallbackTable {
    fn new(capacity: Int, hash_key: (Int) -> Int, keys_equal: (Int, Int) -> Bool, release_key: (Int) -> Int, release_value: (Int) -> Int) -> CallbackTable {
        var wanted: Int = capacity
        if wanted < 8 {
            wanted = 8
        }
        var slots: Int = 8
        while slots < wanted {
            slots = slots * 2
        }
        return CallbackTable {
            length: 0,
            slots: slots,
            hash_key: hash_key,
            keys_equal: keys_equal,
            release_key: release_key,
            release_value: release_value,
        }
    }

    fn fingerprint(&self, key: Int) -> Int {
        return self.hash_key(key)
    }

    fn matches(&self, left: Int, right: Int) -> Bool {
        return self.keys_equal(left, right)
    }

    fn release_key_hook(&self, key: Int) -> Int {
        return self.release_key(key)
    }

    fn release_value_hook(&self, value: Int) -> Int {
        return self.release_value(value)
    }
}

fn main() -> Int {
    // 四个 hook 各自捕获标量：hash 加 seed、相等看 width、释放偏置 bias。
    let seed: Int = 100
    let width: Int = 2
    let bias: Int = 5
    let table: CallbackTable = CallbackTable.new(3, (key: Int) => key + seed, (left: Int, right: Int) => (left - right) * (left - right) <= width, (key: Int) => key + bias, (value: Int) => value - bias)

    // capacity 下限 8：请求 3 个容量得到 8 个槽，length 从 0 开始。
    if table.slots != 8 {
        return 1
    }
    if table.length != 0 {
        return 2
    }

    // hash_key hook 被调用，且用的是捕获的 seed。
    if table.fingerprint(3) != 103 {
        return 3
    }

    // keys_equal hook（两参数回调）被调用；差 2 落在捕获的 width 内。
    if !table.matches(100, 102) {
        return 4
    }
    if table.matches(100, 103) {
        return 5
    }

    // release_key / release_value hook 被调用，各自用的是捕获的 bias。
    if table.release_key_hook(7) != 12 {
        return 6
    }
    if table.release_value_hook(7) != 2 {
        return 7
    }

    // 第二个 handle：capacity 9 向上取整到 16，hook 捕获另一组配置。
    let mul: Int = 10
    let wide: CallbackTable = CallbackTable.new(9, (key: Int) => key * mul + seed, (left: Int, right: Int) => left == right, (key: Int) => key, (value: Int) => value + bias)
    if wide.slots != 16 {
        return 8
    }
    if wide.fingerprint(2) != 120 {
        return 9
    }
    if !wide.matches(7, 7) {
        return 10
    }
    if wide.matches(7, 8) {
        return 11
    }
    if wide.release_value_hook(1) != 6 {
        return 12
    }

    return 42
}
