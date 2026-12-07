//! 给 `unknown member` 诊断补 note：哪个已加载的依赖为这个接收者类型定义了该
//! 方法、导入该怎么写，让"没有这个成员"变成可操作的提示。
//!
//! 为什么补这条提示的是 ql-analysis 而不是 ql-typeck：typeck 的方法查找只扫当前
//! 模块里的 `extend` 块，手里没有任何依赖接口，因此它只能报"没有这个成员"；
//! 而依赖包为 `String` 这类内建类型挂了哪些方法，只有加载过接口工件的这一层
//! 知道。这里在 typeck 已经生成的诊断上追加 note，不改变诊断的位置、措辞与
//! severity：用户看到的仍然是同一个错误，只是多了"它其实由哪个包定义、导入要
//! 怎么写"的可操作性信息。

use ql_ast::{ItemKind as AstItemKind, TypeExprKind};
use ql_diagnostics::Diagnostic;

use crate::symbol_index::is_public;
use crate::types::DependencyInterface;

/// 给每条能对上依赖方法的 `unknown member` 诊断追加 note。
///
/// 对不上依赖方法的诊断逐字节不变，所以没声明相关依赖的工程看到的还是原句。
pub(crate) fn enrich_unknown_member_diagnostics(
    diagnostics: &mut [Diagnostic],
    dependencies: &[DependencyInterface],
) {
    if dependencies.is_empty() {
        return;
    }
    for diagnostic in diagnostics.iter_mut() {
        let Some((member, receiver)) = unknown_member_parts(&diagnostic.message) else {
            continue;
        };
        let mut hints = Vec::new();
        for dependency in dependencies {
            for hint in dependency_method_hints(dependency, member, receiver) {
                if !hints.contains(&hint) {
                    hints.push(hint);
                }
            }
        }
        diagnostic.notes.extend(hints);
    }
}

/// 从 `unknown member` 消息里取出成员名与接收者类型，其他诊断一律 `None`。
///
/// 消息形状取 ql-typeck 报缺成员的那一句：
/// "unknown member `concat` on type `String`"。泛型接收者那版说的是
/// "on type parameter"，这里故意不匹配：类型参数有什么由它的 bound 列表决定，
/// 不是依赖包。
fn unknown_member_parts(message: &str) -> Option<(&str, &str)> {
    let rest = message.strip_prefix("unknown member `")?;
    let (member, rest) = rest.split_once("` on type `")?;
    let (receiver, _) = rest.split_once('`')?;
    Some((member, receiver))
}

/// 每一条 note 对应 `dependency` 里一个 `extend <receiver>` 块声明的 `pub` 方法。
fn dependency_method_hints(
    dependency: &DependencyInterface,
    member: &str,
    receiver: &str,
) -> Vec<String> {
    let package_name = &dependency.artifact().package_name;
    let mut hints = Vec::new();
    for module in &dependency.artifact().modules {
        for item in &module.syntax.items {
            let AstItemKind::Extend(extend_block) = &item.kind else {
                continue;
            };
            let TypeExprKind::Named { path, .. } = &extend_block.target.kind else {
                continue;
            };
            // typeck 的报错只用裸类型名（如 `String`）当 receiver，所以这里只匹配单段
            // 命名目标；多段路径（`pkg.Type`）与泛型目标（`Type[T]`）的 extend 块暂时不出
            // hint——需要先把 receiver 字符串规范化，见 report 的已知缺口。
            let [extended_type] = path.segments.as_slice() else {
                continue;
            };
            if extended_type != receiver {
                continue;
            }
            let defines_member = extend_block
                .methods
                .iter()
                .any(|method| method.name == member && is_public(&method.visibility));
            if !defines_member {
                continue;
            }
            hints.push(format!(
                "`{package_name}` defines `{member}` for `{receiver}` in {}; import it with `use {package_name}.{receiver}.{member}`",
                module.source_path
            ));
        }
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::unknown_member_parts;

    #[test]
    fn reads_the_member_and_receiver_out_of_a_plain_unknown_member_message() {
        assert_eq!(
            unknown_member_parts("unknown member `concat` on type `String`"),
            Some(("concat", "String"))
        );
    }

    #[test]
    fn ignores_messages_that_are_not_plain_unknown_member_diagnostics() {
        assert_eq!(unknown_member_parts("unknown member `len`"), None);
        assert_eq!(
            unknown_member_parts(
                "unknown member `store` on type parameter `T`; its bound(s) `Clone` declare no such method"
            ),
            None
        );
    }
}
