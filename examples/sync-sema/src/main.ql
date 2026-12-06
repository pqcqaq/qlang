// `examples.sync-sema`: the S4.1 end-to-end example for `std.sync`.
//
// `std.sync` is a project-level stdlib package, and a single-file `ql build`
// cannot import stdlib, so this program is the only end-to-end path that goes
// through the public `Semaphore` / `WaitGroup` / `Mutex` API and through the
// runtime ABI behind it (`qlrt_atomic_*` + `qlrt_chan_*`, ABI v1.3).
//
// What it pins, in order:
//
//   1. `Semaphore(2)` bounds how many fiber sections are in flight at once
//      (four producers, observed peak must be exactly 2);
//   2. `Mutex` serializes the read-yield-write critical section: 4 x 50
//      increments without lost updates;
//   3. `Semaphore(0)` is a gate: a waiter fiber stays parked until `release`,
//      and the root fiber keeps running while it is parked;
//   4. `WaitGroup` waits for all four producers, including a `wait()` that
//      starts while the producers are still running;
//   5. `available()` / `try_acquire()` / `release()` accounting.
//
// There is no printing: the exit code is the whole result channel, `42` on
// success and a per-step code otherwise (see the `return` values in `main`).
// `std.task.yield` is the only scheduling point, so every interleaving below
// is deliberate: it is what lets the Mutex test fail if locking regresses.
//
// The cross-fiber observations live in `std.atomic.AtomicInt` heap cells, not
// in module-level `static`s: writing a `static` from a fiber body currently
// traps (a pre-existing backend limitation outside S4.1's scope), while an
// atomic cell is exactly the primitive the concurrency model offers for
// shared state across tasks (spec §9: no cross-task borrows).

use std.atomic.AtomicInt as AtomicInt
use std.sync.Mutex as Mutex
use std.sync.Semaphore as Semaphore
use std.sync.WaitGroup as WaitGroup
use std.task.yield as yield_now

const STATUS_OK: Int = 42

/// Shared observation cells handed to every producer fiber (copies share the
/// same heap cell, which is how the model exposes cross-task state).
struct Observed {
    total: AtomicInt,
    in_flight: AtomicInt,
    peak: AtomicInt,
}

/// Four producers share a `Semaphore(2)` and a `Mutex`; each one records its
/// own ticket into `total` inside the critical section.
fn producer(tokens: Semaphore, group: WaitGroup, guard: Mutex, observed: Observed) -> Int {
    var round: Int = 0
    while round < 50 {
        // (1) 最多两个 producer 同时进入这一段。
        tokens.acquire()
        let running: Int = observed.in_flight.fetch_add(1) + 1
        let seen: Int = observed.peak.load()
        if running > seen {
            observed.peak.store(running)
        }
        yield_now()
        let left: Int = observed.in_flight.fetch_add(0 - 1)

        // (2) 读-让出-写的临界区：没有锁时这里会丢更新。
        guard.lock()
        let before: Int = observed.total.load()
        yield_now()
        observed.total.store(before + 1)
        guard.unlock()

        tokens.release()
        round = round + 1
    }
    // (4) 记账减到 0 时唤醒 `wait()`。
    group.done()
    return 0
}

/// A waiter on a zero-permit semaphore: parked until the root releases it.
fn gate_waiter(gate: Semaphore, started: AtomicInt) -> Int {
    gate.acquire()
    started.store(1)
    return 1
}

fn main() -> Int {
    // Allocation accounting first: a fresh Semaphore(1) is available, a
    // successful try_acquire takes the only permit, and release gives it back.
    let counting: Semaphore = Semaphore.new(1)
    if counting.available() != 1 {
        return 1
    }
    if !counting.try_acquire() {
        return 2
    }
    if counting.available() != 0 {
        return 3
    }
    if counting.try_acquire() {
        return 4
    }
    counting.release()
    if counting.available() != 1 {
        return 5
    }
    counting.free()

    // Four producers, one bounded semaphore, one mutex, one WaitGroup.
    let total: AtomicInt = AtomicInt.new(0)
    let in_flight: AtomicInt = AtomicInt.new(0)
    let peak: AtomicInt = AtomicInt.new(0)
    let observed: Observed = Observed {
        total: total,
        in_flight: in_flight,
        peak: peak,
    }
    let tokens: Semaphore = Semaphore.new(2)
    let guard: Mutex = Mutex.new()
    let group: WaitGroup = WaitGroup.new()
    group.add(4)
    let p0 = go producer(tokens, group, guard, observed)
    let p1 = go producer(tokens, group, guard, observed)
    let p2 = go producer(tokens, group, guard, observed)
    let p3 = go producer(tokens, group, guard, observed)

    // `wait()` starts while the producers are mid-flight; it must register,
    // park, and come back only after the fourth `done()`.
    group.wait()
    let j0: Int = p0.join()
    let j1: Int = p1.join()
    let j2: Int = p2.join()
    let j3: Int = p3.join()

    if peak.load() != 2 {
        return 6
    }
    if total.load() != 200 {
        return 7
    }
    if in_flight.load() != 0 {
        return 8
    }
    // 全部 acquire 都已成对 release：许可回到初始值。
    if tokens.available() != 2 {
        return 9
    }
    guard.free()
    tokens.free()
    group.free()
    total.free()
    in_flight.free()
    peak.free()

    // A zero-permit semaphore is a gate: the waiter parks, the root fiber keeps
    // running, and only `release` lets the waiter through.
    let started: AtomicInt = AtomicInt.new(0)
    let gate: Semaphore = Semaphore.new(0)
    let waiter = go gate_waiter(gate, started)
    yield_now()
    if started.load() != 0 {
        return 10
    }
    gate.release()
    let joined: Int = waiter.join()
    if started.load() != 1 {
        return 11
    }
    gate.free()
    started.free()

    return STATUS_OK
}
