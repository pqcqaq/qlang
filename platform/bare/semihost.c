/*
 * ARM semihosting：S5.0 在 QEMU 上的唯一输出/退出通道。
 *
 * bkpt 0xAB 是 ARM 半主机陷入指令；操作码在 r0，参数块指针在 r1。
 * SYS_WRITEC(0x03) 写一个字符，SYS_WRITE0(0x04) 写以 NUL 结尾的字符串，
 * SYS_EXIT(0x18) 带 ADP 原因码：0x20026 表示正常退出（QEMU 退出码 0），
 * 其他原因码/直接 udf 会让 QEMU 以非 0 退出，测试用它断言失败路径。
 */

static int __semihost_call(int operation, void *parameter) {
    register int r0 __asm__("r0") = operation;
    register void *r1 __asm__("r1") = parameter;
    __asm__ volatile("bkpt 0xAB" : "+r"(r0) : "r"(r1) : "memory");
    return r0;
}

void __semihost_exit(unsigned long code) {
    /* ADP_Stopped_ApplicationExit 表示 main 正常返回；返回值即 Qlang 的退出码。 */
    int block[2];
    block[0] = 0x20026;
    block[1] = (int)code;
    __semihost_call(0x18, block);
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
