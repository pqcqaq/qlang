// S5.3b1 验收样本：裸机 MMIO 负制用例（QEMU mps2-an385）。
//
// 写未映射地址 0x50000000 -> 总线错误 -> BusFault -> 向量表 Default_Handler
// （platform/bare/reset.c）-> semihosting SYS_EXIT(1)。期望 QEMU 退出码 1。
//
// 为什么这个负例不能省：MMIO 的“成功”太容易假阳性了。如果总线错误被悄悄
// 忽略（比如错误地址落在某个实现默认返回 0 的窗口），正例仍然会过；只有
// 负例才能证明访问确实走了设备总线，且故障路径通向可观测的退出码。
// 注意：runtime 的 trap 走 SYS_EXIT 0，所以这里断言故障路径必须看 stderr/
// serial 与预期退出码 1，不能只看“进程退出 0”。
extern "c" {
    fn qlrt_mmio_write32(address: Int, value: U32) -> Void
}

fn main() -> Int {
    qlrt_mmio_write32(0x50000000, 0xDEADBEEF as U32)
    return 0
}
