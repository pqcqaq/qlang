//! P2b2a：`DropImpls::is_copy_like_capture_ty` 的直接单元测试。
//!
//! 谓词是 borrowck / MIR / codegen 共用的唯一口径，所以这里把每一类形状都直接
//! 钉住：标量、copy-like 元素/字段的定长数组与元组、无析构且字段全 copy-like 的
//! struct 为 true；`String`/`TaskHandle`/`Ref`/`Callable`、含析构或含非 copy-like
//! 字段的 struct、长度未知的数组为 false。

mod support;

use ql_hir::ItemKind;
use ql_resolve::BuiltinType;
use ql_typeck::{Ty, TyArrayLen};

fn integer() -> Ty {
    Ty::Builtin(BuiltinType::Int)
}

fn boolean() -> Ty {
    Ty::Builtin(BuiltinType::Bool)
}

fn infinite_array(element: Ty) -> Ty {
    Ty::Array {
        element: Box::new(element),
        len: TyArrayLen::Generic("N".to_owned()),
    }
}

fn fixed_array(element: Ty, len: usize) -> Ty {
    Ty::Array {
        element: Box::new(element),
        len: TyArrayLen::Known(len),
    }
}

fn struct_item_id(module: &ql_hir::Module, name: &str) -> ql_hir::ItemId {
    module
        .items
        .iter()
        .copied()
        .find(|item_id| match &module.item(*item_id).kind {
            ItemKind::Struct(item) => item.name == name,
            _ => false,
        })
        .unwrap_or_else(|| panic!("source should declare struct `{name}`"))
}

fn struct_ty(module: &ql_hir::Module, name: &str) -> Ty {
    Ty::Item {
        item_id: struct_item_id(module, name),
        name: name.to_owned(),
        args: Vec::new(),
    }
}

const SOURCE: &str = r#"
struct Plain {
    count: Int,
    flag: Bool,
    pair: (Int, Int),
    slots: [Int; 2],
}

struct OwnsString {
    name: String,
}

struct HasDrop {
    handle: Int,
}

impl Drop for HasDrop {
    fn drop(move self) -> Void {
        return
    }
}

struct WrapsDrop {
    inner: HasDrop,
}
"#;

#[test]
fn scalars_and_copy_like_containers_are_copy_like_captures() {
    let (module, typeck) = support::analyze(SOURCE);
    let drop_impls = typeck.drop_impls();

    for ty in [integer(), boolean()] {
        assert!(
            drop_impls.is_copy_like_capture_ty(&ty),
            "scalar `{ty:?}` must be copy-like"
        );
    }
    for ty in [
        fixed_array(integer(), 2),
        fixed_array(fixed_array(integer(), 2), 3),
        Ty::Tuple(vec![integer(), boolean()]),
        Ty::Tuple(vec![fixed_array(integer(), 2), Ty::Tuple(vec![integer()])]),
        struct_ty(&module, "Plain"),
    ] {
        assert!(
            drop_impls.is_copy_like_capture_ty(&ty),
            "copy-like aggregate `{ty:?}` must be copy-like"
        );
    }
}

#[test]
fn owning_borrowed_and_unknown_length_shapes_are_not_copy_like_captures() {
    let (module, typeck) = support::analyze(SOURCE);
    let drop_impls = typeck.drop_impls();

    for ty in [
        Ty::Builtin(BuiltinType::String),
        Ty::TaskHandle(Box::new(integer())),
        Ty::Pointer {
            is_const: false,
            inner: Box::new(integer()),
        },
        Ty::Callable {
            params: vec![integer()],
            ret: Box::new(integer()),
        },
        fixed_array(Ty::Builtin(BuiltinType::String), 2),
        Ty::Tuple(vec![integer(), Ty::Builtin(BuiltinType::String)]),
        infinite_array(integer()),
        struct_ty(&module, "OwnsString"),
        struct_ty(&module, "HasDrop"),
        struct_ty(&module, "WrapsDrop"),
    ] {
        assert!(
            !drop_impls.is_copy_like_capture_ty(&ty),
            "`{ty:?}` must not be copy-like"
        );
    }
}
