// 长度泛型数组 `[T; N]` 的端到端例子（默认路径）：长度参数既决定 ABI
// （`[Int; N]` 按具体长度传值），也能在函数体里当 `Int` 读；`[value; N]`
// 用同一个长度参数生成重复数组；泛型体之间可以按同一长度互相委托；
// 嵌套 `[[T; M]; N]` 的两个长度参数各自参与 ABI 与命名。
//
// 退出码把七件事叠加起来：
//   len_of([10, 20, 30])      = 3   （直接读 N）
//   fill(7, three)[1]         = 7   （[value; N]）
//   swapped[0]                = 5   （[Int; 2] 形参与返回）
//   len_of(empty)             = 0   （N = 0）
//   delegated[2]              = 30  （泛型体委托给另一个泛型体）
//   grid_rows(grid)           = 2   （嵌套 [[T; M]; N] 的外层长度）
//   first[1]                  = 2   （嵌套内层 [T; M] 按 M 返回）
// 合计 3 + 7 + 5 + 0 + 30 + 2 + 2 = 49。
fn len_of[N](values: [Int; N]) -> Int {
    return N
}

fn fill[N](value: Int, template: [Int; N]) -> [Int; N] {
    return [value; N]
}

fn swap_pair(pair: [Int; 2]) -> [Int; 2] {
    return [pair[1], pair[0]]
}

fn passthrough[N](values: [Int; N]) -> [Int; N] {
    return values
}

fn forwarded[N](values: [Int; N]) -> [Int; N] {
    return passthrough(values)
}

fn grid_rows[T, M, N](grid: [[T; M]; N]) -> Int {
    return N
}

fn grid_first_row[T, M, N](grid: [[T; M]; N]) -> [T; M] {
    return grid[0]
}

fn main() -> Int {
    let three: [Int; 3] = [10, 20, 30]
    let filled: [Int; 3] = fill(7, three)
    let swapped: [Int; 2] = swap_pair([4, 5])
    let empty: [Int; 0] = []
    let delegated: [Int; 3] = forwarded(three)
    let grid: [[Int; 2]; 2] = [[1, 2], [3, 4]]
    let first: [Int; 2] = grid_first_row(grid)
    return len_of(three) + filled[1] + swapped[0] + len_of(empty)
        + delegated[2] + grid_rows(grid) + first[1]
}
