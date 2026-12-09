# 预处理管线：`qlpp` 接线与 `--stdlib=next`

状态：M1 落地（默认关闭，失败即停）。相关设计：
`docs/plans/2026-12-09-stdlib-architecture-design.md` §5.4（预处理与构建管线的关系）、
§7（M0/M1 行）；预处理器本身见 `crates/qlpp/`。

## 1. 清单语法

```toml
[package]
name = "app"
# 打开包级预处理；缺省 false（也接受 "qlpp"/"none" 的字符串写法）
preprocess = true
# 额外的 #include 搜索目录；相对包根解析，绝对路径原样使用
include = ["include", "vendor/c"]
```

语义：

- `preprocess = false`（缺省）时**完全不调用** `qlpp`：源文件逐字节走今天的读取/解析路径，
  没有行为变化，也没有新增的失败面。
- `preprocess = true` 时，包内每个构建目标源文件在**解析前**先过一遍 `qlpp`，展开结果
  直接进既有前端（不落临时文件）。包根自动进入 `#include` 搜索路径，因此
  `#include "include/x.qlh"` 这类包内相对写法可直接使用。
- `include` 里的目录必须真实存在；清单字段写错或目录缺失一律 fail-closed（非 0 退出），
  不静默降级成「没开预处理」。

## 2. 管线接入点

只接在两处，且都在「源文本已读取、尚未交给前端」之间：

| 场景 | 位置 |
| --- | --- |
| 单文件构建（`ql build <file>`） | `crates/ql-cli/src/build_single_source_input.rs` → `prepare_single_source` 的读文件分支 |
| 项目构建（包内源码合并成 override 文本） | 同函数 `source_override` 分支，走 `qlpp::preprocess_str` |
| 编译期诊断回查 | `crates/ql-cli/src/build_single_source.rs` → `build_single_source_target_with_inputs_result` 末尾的 `annotate_preprocessed_diagnostics` |

预处理后仍会经过既有的 `build_source_rewrites::local_generic_source_override` 兼容改写，
与用户直接写展开后的源码等价；`qlpp` 的行映射在 1:1 展开时保持有效。

诊断策略（§5.4 v1）：

- 预处理自身失败（缺头文件、`#error`、`#if` 表达式写错、include 环等）→ 转成编译器诊断，
  定位在**源头文件**的 `文件:行:列`，并打印 `qlpp` 的消息；
- 预处理成功后编译失败 → 在诊断尾部追加
  `预处理来源：<源文件>:<行>（展开前行号；该行由 qlpp 展开/内联而来）`。

实现：`crates/ql-cli/src/build_preprocess.rs`（`qlpp_options_for` /
`preprocess_package_file` / `preprocess_package_source` / `preprocess_failure` /
`annotate_preprocessed_diagnostics`）。清单读取在
`crates/ql-project/src/manifest.rs` 的 `load_package_preprocess_config`，只读新字段，
不改 `PackageManifest` / `load_project_manifest` 的既有表面。

## 3. `--stdlib=next` 开关

M1–M5 期间默认仍用旧 `stdlib/`；新标准库由 `stdlib2/` 承载（内容由 m2core 维护，
本管线只负责选根）：

```
ql build <file-or-dir> --stdlib=next
ql run   <file-or-dir> --stdlib=next
ql test  <file-or-dir> --stdlib=next
QLANG_STDLIB=next ql build <file-or-dir>          # 环境变量回退
QLANG_STDLIB_ROOT=/path/to/stdlib2 ...             # 显式根（测试/非标准布局）
ql project init <dir> --stdlib next                # 把 stdlib2 根写进生成的依赖
```

- 根定位顺序：`QLANG_STDLIB_ROOT`（必须含 `qlang.toml`）→ 从进程 cwd 逐级向上找
  `stdlib2/`（要求同时有 `stdlib2/qlang.toml` 与 `stdlib2/packages/std`，
  避免同名普通目录被误认）。
- 找不到根时退出码 2，错误信息含 `--stdlib=next`、`stdlib2/` 与搜索起点；
  开关只在解析成功后生效，不会静默回退。
- 选中根的 `include/` 若存在，会追加为 `qlpp` 的 `-I` 搜索目录（供 M2/M3 平台头文件）。
- 未给开关且未设 `QLANG_STDLIB` 时，不解析任何 stdlib 根，默认行为与 M0 完全一致。
- 实现：`crates/ql-cli/src/cli_stdlib.rs`；`build`/`run`/`test` 命令入口在参数解析后
  `apply_stdlib_env` + `validate_selected_stdlib`；`ql project init` 的 `--stdlib` 同时接受
  `next` 哨兵与普通路径（普通路径行为不变）。

## 4. 失败语义汇总

| 情形 | 行为 |
| --- | --- |
| `qlang.toml` 本身 TOML 语法坏（如未闭合 `[package`） | **编译前**失败，退出 1，不写 `llvm-ir`/接口等任何产物；错误含清单路径与 `TOML parse error` |
| `[package].preprocess`/`include` 写错 | 构建失败，退出 1，指出字段与清单路径 |
| `include` 目录不存在 | 构建失败，退出 1，指出条目与解析后路径 |
| `qlpp` 预处理报错 | 构建失败，退出 1，诊断定位到源文件行列 |
| `--stdlib=next` 但找不到 `stdlib2/` | 退出 2，打印期望布局与搜索起点 |
| 未知 `--stdlib` 值 | 退出 2，说明迁移期只支持 `next` |
| 以上均未触发（默认路径） | 与今天逐字节一致 |

## 5. 测试

- `crates/qlpp/tests/preprocess_package.rs`：包内相对 `#include`、平台 `#if` 分支、
  缺头文件诊断定位、条件编译剪枝。
- `crates/ql-project/tests/manifest_preprocess.rs`：缺省关闭、`true`+`include` 列表、
  字符串别名、非法值 fail-closed、包外文件保持 `None`。
- `crates/ql-cli/tests/build_preprocess_pipeline.rs`：关闭时指令不被吞掉、
  开启时宏/include 展开后构建成功、预处理错误带 `文件:行:列`、
  `--stdlib=next` 命中 `stdlib2/` 夹具根、缺失根干净报错、`QLANG_STDLIB` 环境回退。

## 6. 回退

开关默认关闭；M6 翻转默认 stdlib 时单独一个 commit，出问题时删除 `--stdlib` 开关
（或 git revert 该 commit）即可回到旧 `stdlib/`，不需要改动 `qlpp` 或驱动。
