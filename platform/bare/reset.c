/*
 * 裸机复位入口。
 *
 * 链接脚本把 .data 的加载地址（LMA，flash）与运行地址（VMA，RAM）分开，所以这里
 * 要先搬 .data、清零 .bss，再调用 Qlang 生成的 main()。Qlang 的 `main() -> Int`
 * 被 codegen 包成 i32 返回的 C main，返回值就是进程退出码：交给 semihosting 的
 * SYS_EXIT_EXTENDED（semihost.c）后 QEMU 以同一码退出，测试因此可以断言退出码。
 */

extern unsigned long __data_load__, __data_start__, __data_end__;
extern unsigned long __bss_start__, __bss_end__;

extern int main(void);
void __semihost_exit(unsigned long code);

void Default_Handler(void) {
    /* 未预期异常：没有任何恢复路径，直接以失败码退出，避免静默死循环。 */
    __semihost_exit(1);
    for (;;) {
    }
}

void Reset_Handler(void) {
    unsigned long *source = &__data_load__;
    for (unsigned long *destination = &__data_start__; destination < &__data_end__;) {
        *destination++ = *source++;
    }
    for (unsigned long *destination = &__bss_start__; destination < &__bss_end__;) {
        *destination++ = 0;
    }

    __semihost_exit((unsigned long)main());
    for (;;) {
    }
}
