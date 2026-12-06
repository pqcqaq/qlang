# examples.fs-time

`std.fs` + `std.time` 的最小真实用例：在示例包目录下建 `target/fs-time/`，
写一个 16 字节文件、读回校验、追加一字节、用 `monotonic_ms` 量一次
`sleep_ms(40)`、再删文件删目录。

```
cd examples/fs-time
ql run .
echo $LASTEXITCODE   # 42 表示全部步骤通过
```

`main` 不打印任何东西，退出码是唯一结果通道：成功 42；失败是 11..22
（具体步骤）或 90..99（CRT 错误码取反），失败位置直接看代码即可。
临时文件都落在本目录 `target/` 下，该目录被 .gitignore 忽略。
