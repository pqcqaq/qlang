/*
 * ARM semihosting：S5.0 在 QEMU 上的唯一输出/退出通道。
 *
 * bkpt 0xAB 是 ARM 半主机陷入指令；操作码在 r0，参数块指针在 r1。
 * SYS_WRITEC(0x03) 写一个字符，SYS_WRITE0(0x04) 写以 NUL 结尾的字符串，
 * SYS_EXIT_EXTENDED(0x20) 带 [ADP 原因码, 退出码] 参数块：QEMU 以退出码退出；
 * 基 ABI 的 SYS_EXIT(0x18) 只把 r1 当原因码（0x20026 = 正常退出）——两者语义不同，
 * 传错形式会让 QEMU 以 1 退出，测试用它断言失败路径。
 */

static int __semihost_call(int operation, void *parameter) {
    register int r0 __asm__("r0") = operation;
    register void *r1 __asm__("r1") = parameter;
    __asm__ volatile("bkpt 0xAB" : "+r"(r0) : "r"(r1) : "memory");
    return r0;
}

void __semihost_exit(unsigned long code) {
    /*
     * 用 SYS_EXIT_EXTENDED(0x20)：参数块是 [ADP 原因码, 退出码]，QEMU 把块里
     * 的退出码当作进程状态（实测 Cortex-M3/mps2 上 code=7 时 QEMU 退出 7）。
     * 不能用 SYS_EXIT(0x18) 传块指针：旧基 ABI 的 0x18 只把 r1 当原因码本身，
     * QEMU 收到块指针会判成未知原因并以 1 退出（S5.2 证据里的 exit=0 因此不成立）。
     */
    int block[2];
    block[0] = 0x20026; /* ADP_Stopped_ApplicationExit：main 正常返回。 */
    block[1] = (int)code;
    __semihost_call(0x20, block);
    /* 半主机实现不认 SYS_EXIT_EXTENDED 时退回基 ABI，只能区分正常/异常。 */
    __semihost_call(0x18, (void *)(code == 0 ? 0x20026 : 0x20023));
    for (;;) {
    }
}

void __semihost_write_char(char value) {
    char character = value;
    __semihost_call(0x03, &character);
}

void __semihost_write_string(const char *text) {
    __semihost_call(0x04, (void *)text);
}

void __semihost_write(const char *bytes, unsigned long length) {
    for (unsigned long index = 0; index < length; ++index) {
        __semihost_write_char(bytes[index]);
    }
}
