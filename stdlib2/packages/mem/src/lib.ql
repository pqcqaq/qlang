package std.mem

// std.mem —— 原始内存块（stdlib2 / M2）。
//
// 平台矩阵：依赖 std.host 的 alloc / realloc / free / memcpy / memset，凡 host
// 提供这些符号的平台都支持（windows / linux / macos）；bare 目标要 host 的
// 裸机变体提供同样的符号，M2 未验证。
//
// ## 为什么 M2 只有 Block，没有 Box[T]
//
// 两个硬约束叠在一起：
//
// 1. host ABI 的地址是 `Int`（`qlh_alloc(size: Int) -> Int`，见 host/abi/
//    host-v1.abi 的类型映射：i64 → Int），不是指针；
// 2. 语言的 `as` 只允许「整数↔整数、指针↔指针、指针→整数」——**没有**
//    Int → 指针的反向转换（crates/ql-typeck/src/typing.rs 的 check_cast 明确
//    拒绝：fabricated address 不是语言能担保的值）。
//
// 所以 Qlang 侧拿不回 `*mut U8` / `*mut T`，`Block` 只能把地址保存成 `Int`，
// 所有读写都回到 host ABI 以地址参数完成。`Box[T]` 需要「地址 → `*mut T`」
// 这一步（解引用、Drop 时要走指针），在 M2 无法安全表达。等下面任一条落地
// 之后再补 `Box[T]`：
//   * abi-gen 把指针类返回值映射成 `*mut U8`（abi 里加 ptr 类型），或
//   * 语言补上 Int → pointer 的受控转换（unsafe 语义下的 `from_addr`）。
// 旧 stdlib 的 `std.memory` 能直接用指针，是因为它的 extern 是手写的
// `fn malloc(bytes: Int) -> *mut U8`，绕过了 abi 的 i64 地址表示。
//
// ## 错误约定
//
// `alloc` / `realloc` 失败返回 `Err(Errno)`（正的 errno）；`copy_into` 返回
// 「复制的字节数」，失败返回负的 -errno（内部热点路径的裸 Int 形式，§6.1）。
// `Block` 不拥有类型信息，也不实现 Drop：必须显式 `free`（M2 不做所有权推导，
// 避免给出「看起来会自动释放」的假 API）。

use std.core.EINVAL as EINVAL
use std.core.ENOMEM as ENOMEM
use std.core.Errno as Errno
use std.core.errno_of_status as errno_of_status
use std.host.alloc as host_alloc
use std.host.free as host_free
use std.host.memcpy as host_memcpy
use std.host.memset as host_memset
use std.host.realloc as host_realloc
use std.result.Result as Result

/// 一块原始内存：起始地址 + 字节容量。不拥有类型信息，必须显式 `free`。
pub struct Block {
    address: Int,
    size: Int,
}

impl Block {
    /// 从 host ABI 的地址表示与字节容量构造。地址有效性、所有权与对齐由调用方
    /// 保证；`from_raw` 不做任何检查。
    pub fn from_raw(address: Int, size: Int) -> Block {
        return Block {
            address: address,
            size: size,
        }
    }

    /// 起始地址（host ABI 的 `Int` 地址表示）。
    pub fn address(&self) -> Int {
        return self.address
    }

    /// 字节容量。
    pub fn len(&self) -> Int {
        return self.size
    }

    /// 容量为 0（例如 `from_raw(0, 0)` 的空块）。
    pub fn is_empty(&self) -> Bool {
        return self.size == 0
    }
}

/// 分配 `size` 字节（内容未初始化），返回块的首地址。
///
/// `size` 必须 > 0（`alloc(0)` 返回 `Err(EINVAL)`，与 C `malloc(0)` 的
/// implementation-defined 行为划清界限）。失败返回 `Err(ENOMEM)` 或 host
/// 报告的具体 errno。
pub fn alloc(size: Int) -> Result[Block, Errno] {
    if size <= 0 {
        return Result.Err(EINVAL)
    }
    let address: Int = host_alloc(size)
    if address == 0 {
        return Result.Err(ENOMEM)
    }
    if address < 0 {
        return Result.Err(errno_of_status(address))
    }
    return Result.Ok(Block {
        address: address,
        size: size,
    })
}

/// 把块调整到 `size` 字节。失败时**旧块仍然有效**（与 C `realloc` 一致），
/// 成功时返回新块、旧块的地址作废。`size` 必须 > 0。
pub fn realloc(block: Block, size: Int) -> Result[Block, Errno] {
    if size <= 0 {
        return Result.Err(EINVAL)
    }
    let address: Int = host_realloc(block.address, size)
    if address == 0 {
        return Result.Err(ENOMEM)
    }
    if address < 0 {
        return Result.Err(errno_of_status(address))
    }
    return Result.Ok(Block {
        address: address,
        size: size,
    })
}

/// 释放块。只接受本包 `alloc`/`realloc` 返回的块（M2 不做旧 stdlib 那样的
/// 「块所有权校验」；传错地址是调用方的 bug）。
pub fn free(block: Block) -> Void {
    host_free(block.address)
}

/// `T` 的字节大小，即语言内建 `sizeof(T)` 的封装。
///
/// 语言没有显式类型参数（没有 turbofish），零参数泛型函数推不出 `T`，所以这里
/// 带一个**值见证参数**：`size_of(0 as U16)`。见证值只用于类型推导，不会被读取。
pub fn size_of[T](witness: T) -> Int {
    return sizeof(T)
}

/// 用 `byte`（只取低 8 位）填满整块。
pub fn fill(block: Block, byte: Int) -> Void {
    if block.size <= 0 {
        return
    }
    let status: Int = host_memset(block.address, byte, block.size)
    return
}

/// 把 `source` 的内容复制进 `destination`，复制两者容量的较小值；返回复制的
/// 字节数，失败返回负的 -errno（host 的 `memcpy` 成功后返回 dst 地址，这里
/// 换成字节数，出错时保留 host 的负状态码）。
pub fn copy_into(destination: Block, source: Block) -> Int {
    let bytes: Int = if destination.size < source.size {
        destination.size
    } else {
        source.size
    }
    if bytes <= 0 {
        return 0
    }
    let status: Int = host_memcpy(destination.address, source.address, bytes)
    if status < 0 {
        return status
    }
    return bytes
}
