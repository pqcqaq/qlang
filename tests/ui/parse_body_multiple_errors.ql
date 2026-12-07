// 同一函数体内的 3 处独立解析错误：语句级恢复后应各报一条。
fn f() -> Int {
    let = 1
    let = 2
    if true { let = 3 }
    return 0
}
