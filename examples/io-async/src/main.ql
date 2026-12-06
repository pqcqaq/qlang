// `examples.io-async`: the S4.3 concurrency-and-I/O example.
//
// The program does three things, and it does the first two on fibers at the
// same time:
//
//   1. a writer fiber writes `gamma.txt` with `async_write_file`;
//   2. two reader fibers read `alpha.txt` / `beta.txt` with `async_read_file`
//      while that write is still in flight;
//   3. the main fiber collects the three values, then walks the owning-handle
//      side of the same API (`write` / `size` / `pending` / `seek` / `cancel` /
//      `close`) to prove the non-free-function surface works too.
//
// There is no printing: the exit code is the whole result channel, `42` on
// success and the failing operation's `IoError` number otherwise (1..10, the
// table `std.io.IoError.code` pins). Everything is written under
// `target/examples/io-async/`, which is gitignored, so a run leaves no
// tracked artifact behind.
//
// Why this example exists: `std.io.File` is the frozen `fopen` surface, and
// `std.io.AsyncFile` is the additive runtime-backed one (S4.3). A program that
// only calls `read_file`/`write_file` never touches the reactor; the fibers
// and the handle walked below are what make the runtime I/O ABI show up in the
// link, which is the end-to-end contract this example pins.

use std.io.AsyncFile as AsyncFile
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.SeekFrom as SeekFrom
use std.io.async_backend as async_backend
use std.io.async_open as async_open
use std.io.async_read_file as async_read_file
use std.io.async_write_file as async_write_file
use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.option.Option as Option
use std.result.Result as Result
use std.string.String.{len}

// `42` is the success code every committed example uses; a failing run answers
// the `IoError` number of the step that broke instead, so `$LASTEXITCODE`
// alone already says which operation failed.
const STATUS_OK: Int = 42

/// Scratch directory, relative to the process working directory.
fn base_dir() -> String {
    return "target/examples/io-async"
}

/// One file inside the scratch directory.
fn file_path(name: String) -> String {
    return join_path(base_dir(), name)
}

/// `create_dir` is one level at a time, so every ancestor is made explicitly
/// and an existing directory is not an error (the normal case on a rerun).
fn ensure_dir(path: String) -> Result[Int, IoError] {
    if exists(path) {
        return Result.Ok(0)
    }
    create_dir(path)?
    return Result.Ok(1)
}

/// Remove whatever a previous run left behind, then recreate the scratch tree.
/// The `remove_*` results are deliberately ignored: "not there yet" is the
/// normal state on the first run, and every *required* step below uses `?`.
fn prepare() -> Result[Int, IoError] {
    let stale_alpha: Result[Void, IoError] = remove_file(file_path("alpha.txt"))
    let stale_beta: Result[Void, IoError] = remove_file(file_path("beta.txt"))
    let stale_gamma: Result[Void, IoError] = remove_file(file_path("gamma.txt"))
    let stale_dir: Result[Void, IoError] = remove_dir(base_dir())
    ensure_dir("target")?
    ensure_dir("target/examples")?
    ensure_dir(base_dir())?
    return Result.Ok(0)
}

/// The setup phase stays outside the fiber phase on purpose: a reader fiber that
/// started before the file existed would race the writer instead of the
/// completion port, and the example is about the latter.
fn write_inputs() -> Result[Int, IoError] {
    let alpha: Int = async_write_file(file_path("alpha.txt"), "alpha")?
    let beta: Int = async_write_file(file_path("beta.txt"), "beta-beta")?
    return Result.Ok(alpha + beta)
}

/// A reader fiber's result: the byte count, or the negated failing operation
/// number. `go` thunks answer a single `Int` at `join()`, so the `Result` is
/// folded here and "which step broke" survives as the sign/value.
fn read_length(path: String) -> Result[Int, IoError] {
    let contents: String = async_read_file(path)?
    let bytes: Int = contents.len()
    free_string(contents)
    return Result.Ok(bytes)
}

fn read_score(path: String) -> Int {
    let bytes: Result[Int, IoError] = read_length(path)
    return match bytes {
        Result.Ok(length) => length,
        Result.Err(reason) => 0 - reason.code(),
    }
}

// The two reader fibers take no arguments: the path is built inside the fiber,
// which keeps the fiber thunk to "answer an Int" and nothing else.
fn read_alpha() -> Int {
    return read_score(file_path("alpha.txt"))
}

fn read_beta() -> Int {
    return read_score(file_path("beta.txt"))
}

/// The writer fiber: the third concurrent participant. It runs at the same time
/// as `read_alpha` / `read_beta`, on a different `AsyncFile`.
fn write_gamma() -> Int {
    let wrote: Result[Int, IoError] = async_write_file(file_path("gamma.txt"), "gamma-gamma")
    return match wrote {
        Result.Ok(bytes) => bytes,
        Result.Err(reason) => 0 - reason.code(),
    }
}

/// The owning-handle walk. Local file I/O usually completes synchronously, so
/// `pending` is expected to be `0` here; the point is that the same calls that
/// would suspend the fiber on a slow pipe complete in place on a fast file.
fn handle_score() -> Result[Int, IoError] {
    let file: AsyncFile = async_open(file_path("alpha.txt"), OpenMode.Write)?
    let wrote: Int = file.write("ALPHA")?
    if wrote != 5 {
        return Result.Err(IoError.Write)
    }
    let bytes: Int = file.size()?
    if bytes != 5 {
        return Result.Err(IoError.Seek)
    }
    let in_flight: Int = file.pending()
    if in_flight != 0 {
        return Result.Err(IoError.Write)
    }
    let moved: Int = file.seek(0, SeekFrom.Start)?
    if moved != 0 {
        return Result.Err(IoError.Seek)
    }
    // No in-flight operation, so cancel is a successful no-op; the same call
    // completes a suspended read with `Err(IoError.Cancelled)` on the reactor.
    file.cancel()?
    let closed: Int = file.close()?
    if closed != 0 {
        return Result.Err(IoError.Close)
    }
    return Result.Ok(0)
}

fn run() -> Result[Int, IoError] {
    prepare()?

    let written: Int = write_inputs()?
    if written != 14 {
        return Result.Err(IoError.Write)
    }

    // Concurrency: one writer and two readers start before any of them is
    // joined, so all three are live fibers at the same time.
    let writer = go write_gamma()
    let alpha_reader = go read_alpha()
    let beta_reader = go read_beta()
    let gamma_bytes: Int = writer.join()
    let alpha_bytes: Int = alpha_reader.join()
    let beta_bytes: Int = beta_reader.join()

    if gamma_bytes != 11 {
        return Result.Err(IoError.Write)
    }
    if alpha_bytes != 5 {
        return Result.Err(IoError.Read)
    }
    if beta_bytes != 9 {
        return Result.Err(IoError.Read)
    }

    handle_score()?

    // `1` = IOCP reactor, `0` = the synchronous fallback. Both are supported;
    // anything else would mean the ABI answered something it never should.
    let backend: Int = async_backend()
    if backend < 0 {
        return Result.Err(IoError.Read)
    }
    if backend > 1 {
        return Result.Err(IoError.Read)
    }
    return Result.Ok(0)
}

fn main() -> Int {
    let outcome: Result[Int, IoError] = run()
    return match outcome {
        Result.Ok(_) => STATUS_OK,
        Result.Err(reason) => reason.code(),
    }
}
