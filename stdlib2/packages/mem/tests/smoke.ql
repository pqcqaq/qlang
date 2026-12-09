// std.mem 冒烟测试。
//
// 注意：alloc/realloc/free/fill/copy_into 都落在 host ABI 上（qlh_alloc 等）。
// M2 只做到生成 std.host 的 Qlang 入口，host/ql_host.c 还没有接进 `ql` 的
// 链接（crates/ 里没有 qlh_* 的引用），所以本文件的运行期用例要等 host 运行库
// 接线后才能真正跑；现在它先当编译级用例用（`ql build` / emit-ir 通过即可）。
// 纯 Qlang 的部分（Block 访问器、size_of）不依赖 host，可以先跑。

use std.core.Errno as Errno
use std.mem.Block as Block
use std.mem.alloc as alloc
use std.mem.copy_into as copy_into
use std.mem.fill as fill
use std.mem.free as free
use std.mem.realloc as realloc
use std.mem.size_of as size_of
use std.result.Result as Result

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    var failures: Int = 0

    // --- 纯 Qlang：Block 访问器 ---
    let raw_block: Block = Block.from_raw(0, 0)
    failures = failures + check_int(raw_block.address(), 0)
    failures = failures + check_int(raw_block.len(), 0)
    failures = failures + check_bool(raw_block.is_empty(), true)

    let sized_block: Block = Block.from_raw(16, 16)
    failures = failures + check_int(sized_block.len(), 16)
    failures = failures + check_bool(sized_block.is_empty(), false)

    failures = failures + check_int(size_of(0 as U8), 1)
    failures = failures + check_int(size_of(0 as U16), 2)
    failures = failures + check_int(size_of(0 as U32), 4)

    // --- 依赖 host：alloc / fill / copy / free 往返 ---
    let allocated: Result[Block, Errno] = alloc(16)
    let maybe_block: Block = unwrap_block(allocated)
    failures = failures + check_bool(maybe_block.is_empty(), false)
    failures = failures + check_int(maybe_block.len(), 16)

    fill(maybe_block, 65)

    let copied: Result[Block, Errno] = alloc(16)
    let destination: Block = unwrap_block(copied)
    failures = failures + check_int(copy_into(destination, maybe_block), 16)

    let grown: Result[Block, Errno] = realloc(destination, 32)
    let bigger: Block = unwrap_block(grown)
    failures = failures + check_int(bigger.len(), 32)

    free(maybe_block)
    free(bigger)

    // 失败路径：0 字节分配按文档返回 EINVAL。
    let invalid = alloc(0)
    failures = failures + check_bool(is_err_block(invalid), true)

    return failures
}

fn unwrap_block(value: Result[Block, Errno]) -> Block {
    return match value {
        Result.Ok(block) => block,
        Result.Err(_) => Block.from_raw(0, 0),
    }
}

fn is_err_block(value: Result[Block, Errno]) -> Bool {
    return match value {
        Result.Ok(_) => false,
        Result.Err(_) => true,
    }
}
