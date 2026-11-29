# 互操作设计

## 目标

结论：互操作看四件事。

- 调用规则是否稳定
- 边界所有权是否明确
- 构建系统是否好用
- 调试诊断是否跟得上

## 总策略

### 结论一：C ABI 是互操作底座

结论：这条已落地。

C、C++、Rust 三个方向的第一层稳定互操作都围绕 C ABI 展开：ABI 稳定、链接流程成熟、可作为最小公共层。

已落地：

- `extern "c"` 声明与导出定义
- `ql ffi header` 生成 C 头文件，支持 `exports`、`imports`、`both`
- `ql build --header` 只在 `dylib`、`staticlib` 旁生成头文件，其它产物类型报错
- 宿主实测通过的是 `staticlib`：C 与 Rust 各一例

`dylib` 在 Windows + MinGW 上导出失败：`crates/ql-driver/src/toolchain.rs` 用 `/EXPORT:` 传导出符号，MinGW 链接器不认。2 个 `ql-cli` 的 `ffi` 用例因此仍失败。

头文件形如 `int32_t q_add(int32_t left, int32_t right);`，带包含守卫与 `extern "C"` 包裹。只收 public 且带函数体的 `extern "c"` 函数，C 表达不了的签名直接报错。

### 结论二：C++ 必须分阶段推进

结论：三个阶段都还没开始。

计划是 P0 用 C shim 接入 C++ 库、P1 支持常见类与命名空间绑定、P2 再评估异常与模板。直接支持 C++ ABI 与对象模型成本很高。仓库目前没有 C++ 代码、夹具或示例。

### 结论三：Rust 先走稳定边界，再谈更深整合

结论：已落地的 Rust 互操作是 C ABI 桥接，没有绑定生成器。

设计优先方案：`extern "C"` 暴露稳定接口、`bindgen` / `cbindgen` 风格工具生成桥接层、`repr(C)` 包装复杂类型。

现状：`examples/ffi-rust` 的 host 是 Cargo 工程，`build.rs` 链接 Qlang 的 `staticlib`，实测通过。Rust 调 Qlang 导出函数，Qlang 回调 Rust 提供的 `extern "C"` 函数。绑定生成器与 `repr(C)` 包装层未实现。

## 语言层设计

结论：FFI 语法已落地两种形态。

```ql
extern "c" {
    fn strlen(ptr: *const U8) -> USize
}
```

```ql
extern "c" pub fn q_add(left: I32, right: I32) -> I32 {
    return left + right
}
```

边界规则：

- 必须显式写 ABI 字符串，漏写报 ``expected ABI string after `extern` ``
- 指针类型可声明并往返使用：`*const T` / `*mut T`、`&x` 取地址、`*p` 解引用、`none` 空值，均需 `unsafe {}` 包裹。指针赋值与指针算术未实现
- 自动生成安全包装层：未实现
- 导出声明必须带函数体：只写 `extern "c" pub fn ...;` 报 `expected item declaration`

## 构建系统设计

结论：`ql` 已统一编译与链接入口，但还不编译 C 源文件。

- 生成文本 LLVM IR，再调外部 `clang` 得到 `obj`、`asm`、`exe`、`dylib`、`staticlib`
- 仓库不链接 libLLVM，探测与调用在 `crates/ql-driver/src/toolchain.rs`
- 链接可附加额外输入，`link_object_to_executable_with_inputs` 供内部使用
- 没有 CLI 参数或 manifest 字段能编译本地 `.c`
- 桥接代码生成与示例工程模板未实现

## 调试与诊断

结论：诊断能力比设计清单窄。

设计清单有边界布局检查、ABI 不匹配报错、符号缺失诊断、`unsafe` 调用点追踪、`lldb` / `gdb` 调试信息。

现状：只有头文件生成会拒绝 C 表达不了的签名。其余四项都没有专门诊断，生成的 IR 里没有调试信息。

## 推荐顺序

1. 先把 C FFI 做成一等能力
2. 用 C ABI 打通 Rust 互操作
3. 用 shim 稳定支持 C++ 库接入
4. 最后再扩展更直接的 C++ 能力

第 1、2 步已有可用路径（`staticlib`），第 3、4 步未开始。
