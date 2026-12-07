// `Leaf` 有具体析构体；`Splat[T]` 有泛型析构体。`.qi` 只记录析构实现的
// 签名、不记录函数体，所以消费方必须镜像依赖包的泛型 `drop` 体；同时
// `Splat[Leaf]` 的 `Leaf` 字段仍然要析构，两层析构都不能丢。
pub struct Leaf {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

pub fn leaf(sink: *mut Int, stamp: Int) -> Leaf {
    let made: Leaf = Leaf { sink: sink, stamp: stamp }
    return made
}

pub struct Splat[T] {
    value: T,
    sink: *mut Int,
    stamp: Int,
}

impl[T] Drop for Splat[T] {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

pub fn splat[T](value: T, sink: *mut Int, stamp: Int) -> Splat[T] {
    return Splat { value: value, sink: sink, stamp: stamp }
}

pub fn stamp_of[T](value: Splat[T]) -> Int {
    return value.stamp
}
