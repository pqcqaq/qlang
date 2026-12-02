// A scalar `static` owns storage: one module global whose value survives
// between the functions that touch it, so a counter really counts.
//
// `COUNT` is written by two functions and read by a third; the loader
// initializes the global before `main` runs, and every read is a load.
static COUNT: Int = 0
static READY: Bool = false

fn increment() -> Void {
    COUNT = COUNT + 1
    return
}

fn arm() -> Void {
    READY = true
    return
}

fn main() -> Int {
    increment();
    increment();
    arm();
    if READY {
        return COUNT
    }
    return 0
}
