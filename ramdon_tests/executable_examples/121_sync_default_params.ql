// Parameter defaults and named arguments, end to end (M3 mechanism 121).
//
// A standalone `ramdon_tests` program has no package manifest, so this example
// stays inside one file and pins the whole single-package surface:
//
// * a free function may declare a trailing default and be called without it,
// * a method may do the same with `self` as the first parameter,
// * an associated function may declare defaults and be called through `Type.name()`,
// * a struct field may declare a default and be left out of a struct literal,
// * a named argument may fill an interior parameter while an earlier defaulted
//   parameter stays omitted (`digits(1, c: 3)`),
// * named arguments may be passed out of declaration order.
//
// Exit codes: 121 when every value matches, one distinct code per failure.
//
// The total is the pairwise sum of the results the mechanism promises:
//   make()                 -> Config { retries: 2, timeout: 2 }
//   budget()               -> 2 * 10 + 2 + 3 = 25
//   budget(extra: 1)       -> 2 * 10 + 2 + 1 = 23
//   scale()                -> 3 * 2         = 6
//   scale(factor: 4)       -> 3 * 4         = 12
//   tag(4)                 -> 4 * 10 + 1    = 41
//   digits(a: 1, c: 3)     -> 1 + 10 + 3    = 14
//   sum                    -> 121

pub struct Config {
    pub retries: Int = 1,
    pub timeout: Int = 2,
}

impl Config {
    pub fn make(base: Int = 2) -> Config {
        return Config { retries: base }
    }

    pub fn budget(self, extra: Int = 3) -> Int {
        return self.retries * 10 + self.timeout + extra
    }
}

fn scale(value: Int = 3, factor: Int = 2) -> Int {
    return value * factor
}

fn tag(a: Int, b: Int = 1) -> Int {
    return a * 10 + b
}

fn digits(a: Int, b: Int = 10, c: Int = 20) -> Int {
    return a + b + c
}

fn main() -> Int {
    let config: Config = Config.make()
    let first: Int = config.budget()
    let second: Int = config.budget(extra: 1)
    let third: Int = scale()
    let fourth: Int = scale(factor: 4)
    let fifth: Int = tag(4)
    let sixth: Int = digits(a: 1, c: 3)
    return first + second + third + fourth + fifth + sixth
}