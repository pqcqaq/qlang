#!/usr/bin/env bash
# S5.3 bare-metal end-to-end smoke: `ql build --platform thumbv7m --emit exe` + QEMU mps2-an385.
#
# 覆盖：普通裸机程序退出码、`go`/`join`/`scope` 并发程序、失败返回值传播。
# 依赖：
#   - 已构建的 `ql`（默认 target/debug/ql，可用 QLANG_QL 覆盖；路径必须是能跑 ql 的本机路径）
#   - `qemu-system-arm`（PATH 上，或用 QLANG_QEMU 指定；Windows 下可指向 WSL wrapper 脚本）
# 缺 QEMU 时打印 SKIP 并以 0 退出（不把环境缺失当失败，但不会假装验证过）。
#
# 用法（仓库根或任意位置）：
#   platform/bare/qemu-smoke.sh
#   QLANG_QL=/path/to/ql QLANG_QEMU=/path/to/qemu-system-arm platform/bare/qemu-smoke.sh
set -u

repo_root=$(cd "$(dirname "$0")/../.." && pwd)
ql=${QLANG_QL:-$repo_root/target/debug/ql}
qemu=${QLANG_QEMU:-$(command -v qemu-system-arm 2>/dev/null || true)}

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

if [ ! -x "$ql" ]; then
    echo "error: ql binary not found at $ql; build it (cargo build -p ql-cli) or set QLANG_QL" >&2
    exit 2
fi
if [ -z "$qemu" ]; then
    echo "SKIP: qemu-system-arm not found; install qemu-system-arm or set QLANG_QEMU to run the bare-metal smoke" >&2
    echo "      (linked ELF evidence without QEMU: cargo test -p ql-cli --test bare_fiber_executable -- --ignored)"
    exit 0
fi

tmp=$(mktemp -d "${TMPDIR:-/tmp}/qlang-bare-smoke.XXXXXX") || exit 2
trap 'rm -rf "$tmp"' EXIT

hello_source=$tmp/hello.ql
fiber_source=$tmp/fiber.ql
fail_source=$tmp/fail.ql

cat >"$hello_source" <<'QL'
fn main() -> Int {
    return 42
}
QL

cat >"$fiber_source" <<'QL'
fn work(n: Int) -> Int {
    return n * 2
}

fn burn(n: Int) -> Void {
    var i: Int = 0
    while i < n {
        i = i + 1
    }
    return
}

fn main() -> Int {
    let a: Task[Int] = go work(1)
    let b: Task[Int] = go work(2)
    let c: Task[Int] = go work(3)
    let total: Int = a.join() + b.join() + c.join()
    scope {
        go burn(10);
        go burn(20);
    }
    if total == 12 {
        return 0
    }
    return 1
}
QL

cat >"$fail_source" <<'QL'
fn main() -> Int {
    return 1
}
QL

build() {
    local name=$1
    local source=$2
    if ! "$ql" build "$source" --platform thumbv7m --emit exe --output "$tmp/$name.elf" >"$tmp/$name.build.log" 2>&1; then
        cat "$tmp/$name.build.log" >&2
        fail "ql build failed for $name"
    fi
}

expect_exit() {
    local name=$1
    local want=$2
    local run
    for run in 1 2 3; do
        "$qemu" -M mps2-an385 -cpu cortex-m3 -nographic -monitor none -serial none \
            -semihosting-config enable=on,target=native -kernel "$tmp/$name.elf"
        local got=$?
        if [ "$got" -ne "$want" ]; then
            fail "$name run $run: expected exit $want, got $got"
        fi
        echo "PASS $name run $run exit=$got"
    done
}

build hello "$hello_source"
build fiber "$fiber_source"
build fail "$fail_source"

expect_exit hello 42
expect_exit fiber 0
expect_exit fail 1

echo "PASS bare-metal smoke: hello=42, fiber(go/join/scope)=0, fail=1 (each 3 runs) under mps2-an385"
