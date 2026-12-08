//! Single install entry for the direct-dependency bridge.
//!
//! Every startup path resolves the direct dependency bridge once per compiled
//! unit: `ql build` / `ql run` / `ql test` through the reporting edition and
//! `ql check` through the quiet one. Before this module both editions lived in
//! `dependency_bridge_direct.rs` as two hand-copied sequences of the same eight
//! feature passes -- the same order, the same `required_types_by_module_path`
//! accumulation, the same declaration concatenation -- differing only in their
//! error type and in whether the caller seeds extra type requirements.
//!
//! S3 moves those two differences into the sink: a sink both answers
//! [`BridgeInstallSink::extra_type_requirements`] (the seed the mirrored
//! package-under-test unit needs) and names the section order it joins in
//! ([`BridgeInstallSink::declaration_order`]), so the third install site -- the
//! package-under-test bridge in test mode -- can run the same engine without a
//! third copy of the accumulation or of the join.
//!
//! The sequence now lives once, here: [`install_direct_dependency_bridge`] walks
//! the passes and pulls each one through a [`BridgeInstallSink`], whose edition
//! only supplies the renderers. [`SystemCall::ALL`] is the single source of the
//! order the consumer's unit sees, so a rendered section can never be
//! concatenated in a different order than the one it was rendered in.
//!
//! This is deliberately not a name-keyed hook registry. The eight passes have
//! eight different input and output types; a `Box<dyn Any>`-style registry would
//! move those type checks from compile time to run time for no gain.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::build_source_rewrites::{
    RenderedDependencyBridgeItems, join_dependency_bridge_sections,
};
use crate::dependency_bridge_builtin_method_forwarders::RenderedDependencyExtendMethodForwarders;
use crate::dependency_bridge_imports::extend_dependency_bridge_name_requirements;
use crate::dependency_bridge_public_functions::RenderedDependencyPublicFunctionForwarders;
use crate::dependency_bridge_public_methods::RenderedDependencyPublicMethodForwarders;
use crate::dependency_bridge_public_type_renames::{
    DependencyTypeRenames, direct_dependency_type_renames_for_source,
};
use crate::dependency_bridge_public_values::RenderedDependencyPublicValueDeclarations;
use crate::dependency_bridge_trait_default_methods::RenderedDependencyTraitDefaultMethods;

/// Owner module path -> type names required from it.
pub(crate) type NameRequirements = BTreeMap<Vec<String>, BTreeSet<String>>;

/// The install-time passes of the direct dependency bridge.
///
/// The variants name the existing renderers one for one; the variant set, not a
/// string key, is what a new pass extends. [`SystemCall::ALL`] is the order the
/// passes are concatenated in, so declaration order has a single source.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum SystemCall {
    PublicValueDeclarations,
    PublicFunctionForwarders,
    PublicMethodForwarders,
    TraitDefaultMethods,
    ExtendMethodForwarders,
    PublicTypeDeclarations,
    ExternDeclarations,
    DropForwarders,
}

impl SystemCall {
    /// The declaration join order, and the only place it is written down.
    ///
    /// Rendering order is data-flow order and differs from this one (a pass that
    /// needs the accumulated type requirements must render after its producers),
    /// so a section is looked up by feature instead of being joined positionally.
    pub(crate) const ALL: [SystemCall; 8] = [
        Self::PublicTypeDeclarations,
        Self::PublicValueDeclarations,
        Self::ExternDeclarations,
        Self::DropForwarders,
        Self::PublicFunctionForwarders,
        Self::PublicMethodForwarders,
        Self::TraitDefaultMethods,
        Self::ExtendMethodForwarders,
    ];
}

/// Supplies the eight bridge renderers for one edition of the startup paths.
///
/// The reporting edition (`ql build` / `ql run` / `ql test`) renders with a
/// command label and a failure-reporting flag and fails with the CLI exit code;
/// the quiet edition (`ql check`) renders silently and fails with the prepared
/// build error. Everything else -- the pass order, the requirement threading, the
/// declaration join -- is owned by [`install_direct_dependency_bridge`].
pub(crate) trait BridgeInstallSink {
    type Error;

    fn public_value_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<RenderedDependencyPublicValueDeclarations, Self::Error>;

    fn public_function_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_functions_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicFunctionForwarders, Self::Error>;

    fn public_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicMethodForwarders, Self::Error>;

    fn trait_default_methods(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyTraitDefaultMethods, Self::Error>;

    /// Renders the `extend` method forwarders of the builtin receiver types.
    ///
    /// `required_types_by_module_path` is the requirement map the installer has
    /// accumulated so far. The package-under-test sink scans the copied
    /// signatures of its own `extend` blocks while rendering them and records
    /// the type names they spell there (exactly where the hand-written
    /// collection used to record them), so the map is handed in borrowable. A
    /// sink that does not need it leaves it untouched and reports its
    /// requirements through the returned value as before.
    fn extend_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        type_renames: &DependencyTypeRenames,
        required_types_by_module_path: &mut NameRequirements,
    ) -> Result<RenderedDependencyExtendMethodForwarders, Self::Error>;

    fn public_type_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, Self::Error>;

    fn extern_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<String, Self::Error>;

    fn drop_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, Self::Error>;

    /// S3：该 sink 所在编译单元需要从「不是本单元渲染的声明」里取的类型需求。
    ///
    /// test 单元会镜像 package-under-test 自己的声明，而被镜像声明的字段可能只在
    /// 依赖包里出现（`pub struct Wrapper { pub resource: DepResource }`），这些名字
    /// 不会出现在本单元源码里，所以需求的唯一来源是调用方收集后交给 sink。
    /// 默认空 = 该 sink 不镜像外部声明；`ql check` / analysis 的 quiet sink 没有
    /// 镜像单元，因此不需要覆盖它。
    fn extra_type_requirements(
        &self,
        _manifest_path: &Path,
        _source: &str,
    ) -> Result<NameRequirements, Self::Error> {
        Ok(NameRequirements::new())
    }

    /// The type renames this unit renders with.
    ///
    /// The dependency bridge's rename table is a function of two inputs: the
    /// manifest's dependencies and the importing unit's `use ... as` aliases.
    /// The package-under-test bridge copies the package's own declarations, so
    /// it has no dependency-side alias to rename and overrides this with the
    /// empty table. The engine no longer computes the table itself: it asks the
    /// sink and forwards the answer to both the `extend` pass and the source
    /// rewrite, so each sink uses the table its old hand-written path used and
    /// the rendered bytes stay identical.
    fn type_renames(&self, manifest_path: &Path, source: &str) -> DependencyTypeRenames {
        direct_dependency_type_renames_for_source(manifest_path, source)
    }

    /// The declaration join order of the unit this sink installs.
    ///
    /// The dependency bridge and the package-under-test bridge join in different
    /// orders (the latter puts `impl Drop` last and has no value / extern /
    /// trait-default sections), so the order is a sink input. The order itself is
    /// still data -- a list of `SystemCall`s -- and `SystemCall::ALL` is only the
    /// default.
    fn declaration_order(&self) -> &'static [SystemCall] {
        &SystemCall::ALL
    }
}

/// Renders the direct dependency bridge: the one sequence every startup path runs.
///
/// The seed the old signature took as `extra_type_requirements` is now a sink
/// input ([`BridgeInstallSink::extra_type_requirements`]), because it is a
/// property of the unit being installed, not of the engine: a dependency bridge
/// unit has none, a package-under-test unit collects them from the declarations
/// it mirrors. It is merged after the value declarations and before the function
/// forwarders' requirements, exactly where the hand-written sequence merged it.
pub(crate) fn install_direct_dependency_bridge<S: BridgeInstallSink>(
    sink: &S,
    manifest_path: &Path,
    source: &str,
) -> Result<RenderedDependencyBridgeItems, S::Error> {
    let value_declarations = sink.public_value_declarations(manifest_path, source)?;
    let function_forwarders = sink.public_function_forwarders(
        manifest_path,
        source,
        &value_declarations.required_functions_by_module_path,
    )?;
    let mut required_types_by_module_path = value_declarations.required_types_by_module_path;
    let extra_type_requirements = sink.extra_type_requirements(manifest_path, source)?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &extra_type_requirements,
    );
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &function_forwarders.required_types_by_module_path,
    );
    let method_forwarders =
        sink.public_method_forwarders(manifest_path, source, &required_types_by_module_path)?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &method_forwarders.required_types_by_module_path,
    );
    let trait_default_methods =
        sink.trait_default_methods(manifest_path, source, &required_types_by_module_path)?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &trait_default_methods.required_types_by_module_path,
    );
    let type_renames = sink.type_renames(manifest_path, source);
    let extend_method_forwarders = sink.extend_method_forwarders(
        manifest_path,
        source,
        &type_renames,
        &mut required_types_by_module_path,
    )?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &extend_method_forwarders.required_types_by_module_path,
    );
    let type_declarations =
        sink.public_type_declarations(manifest_path, source, &required_types_by_module_path)?;
    let extern_declarations = sink.extern_declarations(manifest_path, source)?;
    let drop_forwarders =
        sink.drop_forwarders(manifest_path, source, &required_types_by_module_path)?;
    let mut sections = BTreeMap::<SystemCall, String>::new();
    sections.insert(SystemCall::PublicTypeDeclarations, type_declarations);
    sections.insert(
        SystemCall::PublicValueDeclarations,
        value_declarations.declarations,
    );
    sections.insert(SystemCall::ExternDeclarations, extern_declarations);
    sections.insert(SystemCall::DropForwarders, drop_forwarders);
    sections.insert(
        SystemCall::PublicFunctionForwarders,
        function_forwarders.forwarders,
    );
    sections.insert(
        SystemCall::PublicMethodForwarders,
        method_forwarders.forwarders,
    );
    sections.insert(
        SystemCall::TraitDefaultMethods,
        trait_default_methods.declarations,
    );
    sections.insert(
        SystemCall::ExtendMethodForwarders,
        extend_method_forwarders.forwarders,
    );
    let declarations = join_system_call_sections(sink.declaration_order(), &sections);
    let mut source_rewrites = function_forwarders.source_rewrites;
    source_rewrites.extend(type_renames.consumer_rewrites(source));
    Ok(RenderedDependencyBridgeItems {
        declarations,
        source_rewrites,
    })
}

/// package-under-test 单元的声明拼接顺序。
///
/// test 单元的镜像声明历史上按「类型 → 函数 → 方法 → extend → drop」拼接：
/// drop 段在最后，且没有 value / extern / trait-default 段。顺序仍由 `SystemCall`
/// 列表表达，与 `SystemCall::ALL` 并列，而不是在拼接处写死；S3 只统一顺序的
/// 数据源，不改变已有的字节输出。
pub(crate) const PACKAGE_UNDER_TEST_DECLARATION_ORDER: [SystemCall; 5] = [
    SystemCall::PublicTypeDeclarations,
    SystemCall::PublicFunctionForwarders,
    SystemCall::PublicMethodForwarders,
    SystemCall::ExtendMethodForwarders,
    SystemCall::DropForwarders,
];

/// Concatenates the rendered sections in [`SystemCall`] order the sink declares.
///
/// The sections arrive keyed by feature, so passing them in any other order is a
/// no-op; `join_dependency_bridge_sections` keeps its existing trimming and
/// blank-line separating behaviour. 顺序由 sink 给出：依赖桥用
/// `SystemCall::ALL`，package-under-test 桥用
/// [`PACKAGE_UNDER_TEST_DECLARATION_ORDER`]，两条路径共用这一处拼接实现。
pub(crate) fn join_system_call_sections(
    order: &[SystemCall],
    sections: &BTreeMap<SystemCall, String>,
) -> String {
    let mut declarations: Option<String> = None;
    for feature in order {
        let Some(section) = sections.get(feature) else {
            continue;
        };
        declarations = Some(match declarations {
            None => section.trim().to_owned(),
            Some(previous) => join_dependency_bridge_sections(&previous, section),
        });
    }
    declarations.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use super::{
        BridgeInstallSink, NameRequirements, PACKAGE_UNDER_TEST_DECLARATION_ORDER, SystemCall,
        install_direct_dependency_bridge, join_system_call_sections,
    };
    use crate::dependency_bridge_builtin_method_forwarders::RenderedDependencyExtendMethodForwarders;
    use crate::dependency_bridge_public_functions::RenderedDependencyPublicFunctionForwarders;
    use crate::dependency_bridge_public_methods::RenderedDependencyPublicMethodForwarders;
    use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
    use crate::dependency_bridge_public_values::RenderedDependencyPublicValueDeclarations;
    use crate::dependency_bridge_trait_default_methods::RenderedDependencyTraitDefaultMethods;

    /// 记录统一安装器把哪些需求交给类型声明 / drop 两个 pass 的测试 sink。
    ///
    /// 它同时覆盖 S3 的两个 sink 输入：`extra` 是「镜像声明带来的额外类型需求」，
    /// `package_order` 让 `declaration_order` 返回 package-under-test 的顺序，从而
    /// 验证拼接顺序确实由 sink（而不是写死的 `SystemCall::ALL`）决定。
    #[derive(Default)]
    struct RecordingSink {
        extra: NameRequirements,
        package_order: bool,
        extend_records_requirements: bool,
        seen_type_requirements: RefCell<Vec<NameRequirements>>,
        seen_drop_requirements: RefCell<Vec<NameRequirements>>,
    }

    impl BridgeInstallSink for RecordingSink {
        type Error = u8;

        fn public_value_declarations(
            &self,
            _manifest_path: &Path,
            _source: &str,
        ) -> Result<RenderedDependencyPublicValueDeclarations, u8> {
            // 非空段：安装器会跳过空段，这里要让 value 段在拼接结果里可见。
            Ok(RenderedDependencyPublicValueDeclarations {
                declarations: "values".to_owned(),
                ..Default::default()
            })
        }

        fn public_function_forwarders(
            &self,
            _manifest_path: &Path,
            _source: &str,
            _required_functions_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
        ) -> Result<RenderedDependencyPublicFunctionForwarders, u8> {
            Ok(RenderedDependencyPublicFunctionForwarders {
                forwarders: "functions".to_owned(),
                ..Default::default()
            })
        }

        fn public_method_forwarders(
            &self,
            _manifest_path: &Path,
            _source: &str,
            _required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
        ) -> Result<RenderedDependencyPublicMethodForwarders, u8> {
            Ok(RenderedDependencyPublicMethodForwarders {
                forwarders: "methods".to_owned(),
                ..Default::default()
            })
        }

        fn trait_default_methods(
            &self,
            _manifest_path: &Path,
            _source: &str,
            _required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
        ) -> Result<RenderedDependencyTraitDefaultMethods, u8> {
            Ok(RenderedDependencyTraitDefaultMethods {
                declarations: "trait-defaults".to_owned(),
                ..Default::default()
            })
        }

        fn extend_method_forwarders(
            &self,
            _manifest_path: &Path,
            _source: &str,
            _type_renames: &DependencyTypeRenames,
            required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
        ) -> Result<RenderedDependencyExtendMethodForwarders, u8> {
            if self.extend_records_requirements {
                required_types_by_module_path.insert(
                    vec!["extend-owner".to_owned()],
                    BTreeSet::from(["ExtendRequirement".to_owned()]),
                );
            }
            Ok(RenderedDependencyExtendMethodForwarders {
                forwarders: "extend".to_owned(),
                required_types_by_module_path: BTreeMap::new(),
            })
        }

        fn public_type_declarations(
            &self,
            _manifest_path: &Path,
            _source: &str,
            required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
        ) -> Result<String, u8> {
            self.seen_type_requirements
                .borrow_mut()
                .push(required_types_by_module_path.clone());
            Ok("types".to_owned())
        }

        fn extern_declarations(&self, _manifest_path: &Path, _source: &str) -> Result<String, u8> {
            Ok("externs".to_owned())
        }

        fn drop_forwarders(
            &self,
            _manifest_path: &Path,
            _source: &str,
            required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
        ) -> Result<String, u8> {
            self.seen_drop_requirements
                .borrow_mut()
                .push(required_types_by_module_path.clone());
            Ok("drops".to_owned())
        }

        fn extra_type_requirements(
            &self,
            _manifest_path: &Path,
            _source: &str,
        ) -> Result<NameRequirements, u8> {
            Ok(self.extra.clone())
        }

        fn declaration_order(&self) -> &'static [SystemCall] {
            if self.package_order {
                &PACKAGE_UNDER_TEST_DECLARATION_ORDER
            } else {
                &SystemCall::ALL
            }
        }
    }

    fn filled_sections() -> BTreeMap<SystemCall, String> {
        let mut sections = BTreeMap::new();
        sections.insert(SystemCall::PublicTypeDeclarations, "types".to_owned());
        sections.insert(SystemCall::PublicValueDeclarations, "values".to_owned());
        sections.insert(SystemCall::ExternDeclarations, "externs".to_owned());
        sections.insert(SystemCall::DropForwarders, "drops".to_owned());
        sections.insert(SystemCall::PublicFunctionForwarders, "functions".to_owned());
        sections.insert(SystemCall::PublicMethodForwarders, "methods".to_owned());
        sections.insert(SystemCall::TraitDefaultMethods, "trait-defaults".to_owned());
        sections.insert(SystemCall::ExtendMethodForwarders, "extend".to_owned());
        sections
    }

    #[test]
    fn every_feature_is_joined_once_in_canonical_order() {
        assert_eq!(
            join_system_call_sections(&SystemCall::ALL, &filled_sections()),
            "types\n\nvalues\n\nexterns\n\ndrops\n\nfunctions\n\nmethods\n\ntrait-defaults\n\nextend"
        );
    }

    #[test]
    fn package_under_test_order_puts_drop_last() {
        // 这个顺序只由 sink 的 `declaration_order` 提供；map 的插入顺序不影响
        // 输出，缺失的段按既有 join 行为跳过。
        assert_eq!(
            join_system_call_sections(&PACKAGE_UNDER_TEST_DECLARATION_ORDER, &filled_sections()),
            "types\n\nfunctions\n\nmethods\n\nextend\n\ndrops"
        );
    }

    #[test]
    fn installer_pulls_extra_requirements_from_the_sink() {
        let dependency_owner = vec!["dep".to_owned()];
        let resource = BTreeSet::from(["Resource".to_owned()]);
        let mut extra = NameRequirements::new();
        extra.insert(dependency_owner.clone(), resource.clone());
        let sink = RecordingSink {
            extra,
            ..RecordingSink::default()
        };
        let rendered = install_direct_dependency_bridge(&sink, Path::new("qlang.toml"), "")
            .expect("recording sink never fails");
        assert_eq!(
            rendered.declarations,
            "types\n\nvalues\n\nexterns\n\ndrops\n\nfunctions\n\nmethods\n\ntrait-defaults\n\nextend"
        );
        let seen = sink.seen_type_requirements.borrow();
        let first = seen.first().expect("type declaration pass should run");
        assert_eq!(
            first.get(&dependency_owner),
            Some(&resource),
            "the sink's extra type requirements must reach the type declaration pass"
        );
        let seen_drop = sink.seen_drop_requirements.borrow();
        assert_eq!(
            seen_drop
                .first()
                .and_then(|requirements| requirements.get(&dependency_owner)),
            Some(&resource),
            "the sink's extra type requirements must reach the drop forwarder pass"
        );
    }

    #[test]
    fn installer_joins_in_the_order_the_sink_declares() {
        let sink = RecordingSink {
            package_order: true,
            ..RecordingSink::default()
        };
        let rendered = install_direct_dependency_bridge(&sink, Path::new("qlang.toml"), "")
            .expect("recording sink never fails");
        assert_eq!(
            rendered.declarations, "types\n\nfunctions\n\nmethods\n\nextend\n\ndrops",
            "the install engine must join in the sink's order, not SystemCall::ALL's"
        );
    }

    /// S3: the package-under-test sink's `extend` collector records the type
    /// requirements of its copied signatures while it renders, so the installer
    /// hands it the accumulated map. A requirement recorded there must still be
    /// visible to the later type declaration pass -- that is what makes the
    /// borrow an install-engine contract and not a sink-local cache.
    #[test]
    fn installer_hands_the_extend_pass_the_accumulated_requirements() {
        let sink = RecordingSink {
            extend_records_requirements: true,
            ..RecordingSink::default()
        };
        install_direct_dependency_bridge(&sink, Path::new("qlang.toml"), "")
            .expect("recording sink never fails");
        let seen = sink.seen_type_requirements.borrow();
        let requirements = seen.first().expect("type declaration pass should run");
        assert_eq!(
            requirements.get(&vec!["extend-owner".to_owned()]).cloned(),
            Some(BTreeSet::from(["ExtendRequirement".to_owned()])),
            "requirements the extend pass records into the installer's map must reach the type declaration pass"
        );
    }
}
