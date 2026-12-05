fn zero[T]() -> Int {
    return sizeof(T);
}

fn main() -> Int {
    let n: Int = zero();
    return n;
}
