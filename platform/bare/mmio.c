/*
 * MMIO 与临界区垫片（S5.3 的 std.bare/std.mmio 会引用；S5.0 仅编译，不引用，
 * 由 --gc-sections 丢弃）。volatile 指针保证每次访问都真的读/写设备寄存器。
 */

unsigned char qlx_mmio_read8(unsigned long address) {
    return *(volatile unsigned char *)address;
}

unsigned short qlx_mmio_read16(unsigned long address) {
    return *(volatile unsigned short *)address;
}

unsigned int qlx_mmio_read32(unsigned long address) {
    return *(volatile unsigned int *)address;
}

void qlx_mmio_write8(unsigned long address, unsigned char value) {
    *(volatile unsigned char *)address = value;
}

void qlx_mmio_write16(unsigned long address, unsigned short value) {
    *(volatile unsigned short *)address = value;
}

void qlx_mmio_write32(unsigned long address, unsigned int value) {
    *(volatile unsigned int *)address = value;
}

/* 关中断/恢复：返回进入前的 PRIMASK，恢复时写回，允许嵌套。 */
unsigned int qlx_irq_save(void) {
    unsigned int primask;
    __asm__ volatile("mrs %0, primask" : "=r"(primask));
    __asm__ volatile("cpsid i" ::: "memory");
    return primask;
}

void qlx_irq_restore(unsigned int state) {
    __asm__ volatile("msr primask, %0" ::"r"(state) : "memory");
}
