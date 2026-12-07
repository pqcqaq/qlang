// 同一泛型声明只允许一个 `impl[T] Drop`：两个析构体都声明“我会释放这份
// 资源”，而实例化时该用哪一个没有任何依据，所以必须报错而不是静默选一个。
struct Splat[T] {
    value: T,
}

impl[T] Drop for Splat[T] {
    fn drop(move self) -> Void {
        return
    }
}

impl[T] Drop for Splat[T] {
    fn drop(move self) -> Void {
        return
    }
}
