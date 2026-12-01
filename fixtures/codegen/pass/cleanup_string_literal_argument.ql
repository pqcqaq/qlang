// A deferred call may take a string literal: the cleanup whitelist covers
// `hir::ExprKind::String`, so the literal is rendered at the scope-exit site
// rather than rejected by the LLVM IR backend foundation.

fn take_text(text: String) -> Int {
    return 5
}

fn main() -> Int {
    defer take_text("hello")
    return 0
}
