/*
 * S5.0 裸机默认链接脚本（lm3s6965evb 与 mps2-an385 的内存布局一致：
 * FLASH 0x00000000 起 256K，RAM 0x20000000 起 16K）。
 *
 * 向量表必须放在 flash 起始（KEEP 防止 --gc-sections 丢掉），.data 的加载地址
 * 在 flash、运行地址在 RAM，由 Reset_Handler 搬运。.ql_stacks 是 S5.1 静态
 * 任务栈池的落点，S5.0 只是预留段。
 */

ENTRY(Reset_Handler)

MEMORY
{
  FLASH (rx)  : ORIGIN = 0x00000000, LENGTH = 256K
  RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 16K
}

_estack = ORIGIN(RAM) + LENGTH(RAM);

SECTIONS
{
  .text :
  {
    KEEP(*(.vectors))
    *(.text*)
    *(.rodata*)
  } > FLASH

  .data :
  {
    __data_start__ = .;
    *(.data*)
    __data_end__ = .;
  } > RAM AT > FLASH
  __data_load__ = LOADADDR(.data);

  .bss (NOLOAD) :
  {
    __bss_start__ = .;
    *(.bss*)
    *(COMMON)
    __bss_end__ = .;
  } > RAM

  .ql_stacks (NOLOAD) :
  {
    /* S5.3b：栈区前面每槽带一段 no-access 守卫带，MPU region 基址要求 32 字节
     * 对齐，所以段起点显式对齐（运行时的 StackArena 也是 repr(align(32))）。 */
    __ql_stacks_start = ALIGN(32);
    *(.ql_stacks)
    __ql_stacks_end = .;
  } > RAM

  /DISCARD/ :
  {
    *(.ARM.exidx*)
    *(.ARM.extab*)
  }
}
