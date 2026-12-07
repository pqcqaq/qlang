use ql_mir::ClosureId;
use ql_span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureFacts {
    pub closure: ClosureId,
    pub escapes: Vec<ClosureEscape>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClosureEscape {
    pub span: Span,
    pub kind: ClosureEscapeKind,
}

/// P2b2a：闭包值离开定义函数的各种途径。
///
/// 新增的 `StructField`/`TupleElement`/`ArrayElement`/`StaticItem`/`TaskSpawn`
/// 让逃逸点从 P2b1 的粗粒度「字段或元素」「`go` 任务」细化为具体容器形状，
/// 诊断与 `ql ownership` 的调试输出都能指出闭包值到底被存进了哪里。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClosureEscapeKind {
    Return,
    CallArgument,
    CallCallee,
    StructField,
    TupleElement,
    ArrayElement,
    StaticItem,
    TaskSpawn,
    CapturedByClosure { outer: ClosureId },
}
