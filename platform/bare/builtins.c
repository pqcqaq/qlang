/*
 * freestanding 目标缺少 libc 时由编译器/IR 直接引用的符号。
 *
 * clang 在 -nostdlib 下仍然会为 memcpy/memset 之类的内建调用生成对同名符号的
 * 引用，而 LLVM IR 也可能直接 call；这里给最小实现。
 *
 * memcmp 的长度参数是 unsigned long long：codegen 按 ABI v1.3 把长度声明成 i64，
 * 所以实现必须收 64 位，否则 ARM 上 r2:r3 传参与 32 位声明不匹配。
 * __aeabi_unwind_cpp_pr0/pr1 是 clang 为异常表生成的引用；S5.0 不链接
 * libunwind，用空桩让链接通过（.ARM.exidx 已在链接脚本里丢弃）。
 */

typedef unsigned long size_t;

void *memcpy(void *destination, const void *source, size_t count) {
    unsigned char *to = destination;
    const unsigned char *from = source;
    while (count-- != 0) {
        *to++ = *from++;
    }
    return destination;
}

void *memmove(void *destination, const void *source, size_t count) {
    unsigned char *to = destination;
    const unsigned char *from = source;
    if (to < from) {
        while (count-- != 0) {
            *to++ = *from++;
        }
    } else {
        to += count;
        from += count;
        while (count-- != 0) {
            *--to = *--from;
        }
    }
    return destination;
}

void *memset(void *destination, int value, size_t count) {
    unsigned char *to = destination;
    while (count-- != 0) {
        *to++ = (unsigned char)value;
    }
    return destination;
}

int memcmp(const void *left, const void *right, unsigned long long count) {
    const unsigned char *a = left;
    const unsigned char *b = right;
    while (count != 0) {
        if (*a != *b) {
            return (int)*a - (int)*b;
        }
        ++a;
        ++b;
        --count;
    }
    return 0;
}

void __aeabi_unwind_cpp_pr0(void) {}
void __aeabi_unwind_cpp_pr1(void) {}
