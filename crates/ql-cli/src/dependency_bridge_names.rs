use ql_ast::{FunctionDecl, Param, ReceiverKind, Visibility};

pub(crate) use self::externs::{
    DependencyExternOwner, claim_dependency_extern_symbol, record_dependency_extern_declaration,
};
pub(crate) use self::identifiers::{
    dependency_drop_export_name, dependency_public_function_value_alias_name,
};
use self::identifiers::{
    dependency_public_function_export_name, dependency_public_method_export_name,
};

mod externs;
mod identifiers;

pub(crate) fn supports_dependency_public_function_import_bridge(function: &FunctionDecl) -> bool {
    function.visibility == Visibility::Public
        && function.abi.is_none()
        && !function.is_async
        && !function.is_unsafe
        && function.generics.is_empty()
        && function.where_clause.is_empty()
        && function
            .params
            .iter()
            .all(|param| matches!(param, Param::Regular { .. }))
}

pub(crate) fn supports_dependency_public_function_export_bridge(function: &FunctionDecl) -> bool {
    supports_dependency_public_function_import_bridge(function) && function.body.is_some()
}

/// Declares the `extern "c"` symbol one imported dependency public function is
/// reached through.
///
/// The declaration is what the `const` local aliases bind to, so it is rendered
/// once per exporting symbol even when the consumer imports that symbol under
/// several local names.
pub(crate) fn render_imported_dependency_public_function_export_declaration(
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_function_import_bridge(function) {
        return None;
    }
    let params = render_dependency_bridge_param_list(function, contents);
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let export_name =
        dependency_public_function_export_name(module_import_path, function.name.as_str());
    Some(format!(
        "extern \"c\" fn {export_name}({params}){return_suffix}"
    ))
}

/// Binds an exported dependency symbol to the local name the consumer imports it
/// under.
///
/// A renamed import (`use depa.describe as describe_a` next to
/// `use depb.describe as describe_b`) binds each package to its own local name,
/// so two dependencies that both export `describe` coexist: neither is declared
/// under the symbol name the two share.
pub(crate) fn render_imported_dependency_public_function_local_alias(
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
    local_name: &str,
) -> Option<String> {
    if !supports_dependency_public_function_import_bridge(function) {
        return None;
    }
    let export_name =
        dependency_public_function_export_name(module_import_path, function.name.as_str());
    if function_has_parameter_defaults(function) {
        return Some(render_defaulted_callable_forwarder(
            local_name,
            &export_name,
            function,
            contents,
        ));
    }
    let callable_type = render_dependency_bridge_callable_type(function, contents);
    Some(format!(
        "const {local_name}: {callable_type} = {export_name}"
    ))
}

/// Renders a real function standing in for one defaulted imported callable.
///
/// A `const` binding types as a plain callable value, and a callable type has no
/// parameter defaults at all: the consumer's arity check would reject every call
/// that omits a defaulted argument before the exporting package is reached.
/// Declaring the forwarder as a function keeps the defaults on the callable the
/// consumer actually calls, and its body forwards every argument to the
/// `extern "c"` symbol the defaultless bridge already emits.
fn render_defaulted_callable_forwarder(
    local_name: &str,
    export_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> String {
    let params = render_dependency_bridge_param_list_with_defaults(function, contents);
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let forwarded_args = render_dependency_bridge_arg_list(function);
    let mut rendered = format!("fn {local_name}({params}){return_suffix} {{\n");
    if function.return_type.is_some() {
        rendered.push_str(&format!("    return {export_name}({forwarded_args})\n"));
    } else {
        rendered.push_str(&format!("    {export_name}({forwarded_args})\n"));
    }
    rendered.push('}');
    rendered
}

/// Aliases one imported bridge forwarder under a module-qualified name.
///
/// A `use <package> as <alias>` import reaches the resolver as a member
/// expression (`alias.symbol`), and the resolver folds that back to the package
/// path instead of the symbol. The bridge therefore rewrites those member
/// expressions to this alias, which resolves like any other local callable while
/// still pointing at the package export symbol.
pub(crate) fn render_imported_dependency_public_function_value_alias(
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_function_import_bridge(function) {
        return None;
    }
    let export_name =
        dependency_public_function_export_name(module_import_path, function.name.as_str());
    let value_alias_name =
        dependency_public_function_value_alias_name(module_import_path, function.name.as_str());
    if function_has_parameter_defaults(function) {
        return Some(render_defaulted_callable_forwarder(
            &value_alias_name,
            &export_name,
            function,
            contents,
        ));
    }
    let callable_type = render_dependency_bridge_callable_type(function, contents);
    Some(format!(
        "const {value_alias_name}: {callable_type} = {export_name}"
    ))
}

pub(crate) fn render_dependency_public_function_export_wrapper(
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_function_export_bridge(function) {
        return None;
    }
    let params = render_dependency_bridge_param_list(function, contents);
    let args = render_dependency_bridge_arg_list(function);
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let export_name =
        dependency_public_function_export_name(module_import_path, function.name.as_str());
    let mut rendered = format!("extern \"c\" pub fn {export_name}({params}){return_suffix} {{\n");
    if function.return_type.is_some() {
        rendered.push_str(&format!("    return {}({args})\n", function.name));
    } else {
        rendered.push_str(&format!("    {}({args})\n", function.name));
    }
    rendered.push('}');
    Some(rendered)
}

/// Whether one `impl`/`extend` member is bridged across packages.
///
/// Two shapes cross the boundary: a method, whose receiver is the first
/// parameter and whose remaining parameters are plain values, and an associated
/// function, which has no receiver at all (`impl Thing { pub fn make(value:
/// Int) -> Thing }`, `extend Int { pub fn answer() -> Int }`). The receiver
/// shape decides how the bridge hands the value across -- a pointer for `self`,
/// the value for `move self`, nothing for an associated function -- but both
/// shapes cross as one `extern "c"` symbol, so both are admitted here.
/// Whether one `impl`/`extend` member is reached through a receiver
/// (`self`, `var self`, `move self`) rather than through its type name.
pub(crate) fn dependency_bridge_method_takes_receiver(function: &FunctionDecl) -> bool {
    matches!(function.params.first(), Some(Param::Receiver { .. }))
}

pub(crate) fn supports_dependency_public_method_import_bridge(function: &FunctionDecl) -> bool {
    function.visibility == Visibility::Public
        && function.abi.is_none()
        && !function.is_async
        && !function.is_unsafe
        && function.generics.is_empty()
        && function.where_clause.is_empty()
        && function
            .params
            .iter()
            .enumerate()
            .all(|(index, param)| match param {
                Param::Receiver { .. } => index == 0,
                Param::Regular { .. } => true,
            })
}

fn supports_dependency_public_method_export_bridge(function: &FunctionDecl) -> bool {
    supports_dependency_public_method_import_bridge(function) && function.body.is_some()
}

pub(crate) fn render_imported_dependency_public_method_forwarder(
    module_import_path: &[String],
    struct_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    render_imported_dependency_method_forwarder(
        module_import_path,
        "impl",
        struct_name,
        function,
        contents,
    )
}

/// Declares one imported dependency `extend <builtin>` method.
///
/// A builtin receiver type has no `impl` block the consumer could declare, so the
/// forwarder writes the `extend` block itself. The consumer's method lookup scans
/// every `extend` block in its module, which is what lets `text.size()` find the
/// method the exporting package declared.
pub(crate) fn render_imported_dependency_builtin_method_forwarder(
    module_import_path: &[String],
    builtin_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    render_imported_dependency_method_forwarder(
        module_import_path,
        "extend",
        builtin_name,
        function,
        contents,
    )
}

/// Declares one imported dependency `extend <builtin>` method under the bare
/// name the consumer imports it by.
///
/// The `extend` block forwarder only makes the method spellable as a member
/// (`text.size()`). A bare use of it -- a direct call `size(text)` and the
/// method as a value `apply(size, text)` alike -- names no member, so the
/// consumer's resolver leaves the import path in the MIR and the backend finds
/// no local item to lower. This forwarder is that local item: a free function
/// of the same name, taking the receiver as its first parameter, calling the
/// same `__ql_bridge_method_...` export the `extend` block calls.
pub(crate) fn render_imported_dependency_builtin_method_value_forwarder(
    module_import_path: &[String],
    builtin_name: &str,
    local_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_method_import_bridge(function) {
        return None;
    }
    let Some(receiver_kind) = dependency_bridge_receiver_kind(function) else {
        return render_imported_dependency_associated_function_value_forwarder(
            module_import_path,
            builtin_name,
            local_name,
            function,
            contents,
        );
    };
    let receiver_param = free_forwarder_param_name(function, "bridge_receiver");
    let regular_params = render_dependency_bridge_param_list_with_defaults(function, contents);
    let params = if regular_params.is_empty() {
        format!("{receiver_param}: {builtin_name}")
    } else {
        format!("{receiver_param}: {builtin_name}, {regular_params}")
    };
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let export_name = dependency_public_method_export_name(
        module_import_path,
        builtin_name,
        function.name.as_str(),
    );
    let mut rendered = format!("fn {local_name}({params}){return_suffix} {{\n");
    let forwarded_receiver = match receiver_kind {
        ReceiverKind::ReadOnly | ReceiverKind::Shared => {
            format!("unsafe {{ &{receiver_param} }}")
        }
        ReceiverKind::Mutable | ReceiverKind::Exclusive => {
            // A `var self` method needs an assignable receiver place, and a
            // value parameter is not one. Rebinding it as a `var` gives the
            // call a writable place; a builtin value is a plain copy, so the
            // rebinding owns nothing.
            let place = free_forwarder_param_name(function, "receiver_place");
            rendered.push_str(&format!(
                "    var {place}: {builtin_name} = {receiver_param}\n"
            ));
            format!("unsafe {{ &{place} }}")
        }
        ReceiverKind::Move => receiver_param.clone(),
    };
    let forwarded_args = render_dependency_bridge_method_arg_list(&forwarded_receiver, function);
    if function.return_type.is_some() {
        rendered.push_str(&format!("    return {export_name}({forwarded_args})\n"));
    } else {
        rendered.push_str(&format!("    {export_name}({forwarded_args})\n"));
    }
    rendered.push('}');
    Some(rendered)
}

/// Renders one imported associated function as the free local item a bare call
/// needs.
///
/// `use dep.answer as answer` followed by `answer()` names no member and no
/// receiver, so the consumer's MIR keeps the import path and the backend finds
/// no declaration to lower. The free forwarder is that declaration: a plain
/// function of the imported local name, taking only the regular parameters and
/// calling the export symbol.
fn render_imported_dependency_associated_function_value_forwarder(
    module_import_path: &[String],
    builtin_name: &str,
    local_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_method_import_bridge(function) {
        return None;
    }
    let params = render_dependency_bridge_param_list(function, contents);
    let forwarded_args = render_dependency_bridge_arg_list(function);
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let export_name = dependency_public_method_export_name(
        module_import_path,
        builtin_name,
        function.name.as_str(),
    );
    let mut rendered = format!("fn {local_name}({params}){return_suffix} {{\n");
    if function.return_type.is_some() {
        rendered.push_str(&format!("    return {export_name}({forwarded_args})\n"));
    } else {
        rendered.push_str(&format!("    {export_name}({forwarded_args})\n"));
    }
    rendered.push('}');
    Some(rendered)
}

/// A parameter name of a rendered free forwarder that no regular parameter of the
/// method already uses.
fn free_forwarder_param_name(function: &FunctionDecl, base: &str) -> String {
    let mut name = base.to_owned();
    while function
        .params
        .iter()
        .any(|param| matches!(param, Param::Regular { name: existing, .. } if existing == &name))
    {
        name.push('_');
    }
    name
}

/// Renders the consumer-side forwarder of one imported associated function.
///
/// An associated function is callable through its type name only
/// (`Thing.make(...)`), and that spelling resolves against an `impl`/`extend`
/// block holding a receiver-less `fn` of that name. So the forwarder is the
/// same block its receiver-bearing siblings get, minus the receiver: the
/// `extern "c"` symbol takes the plain parameters, and the block method
/// forwards them.
fn render_imported_dependency_associated_function_forwarder(
    module_import_path: &[String],
    block_keyword: &str,
    receiver_type: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_method_import_bridge(function) {
        return None;
    }
    let ffi_params = render_dependency_bridge_param_list(function, contents);
    let method_params = render_dependency_bridge_param_list_with_defaults(function, contents);
    let forwarded_args = render_dependency_bridge_arg_list(function);
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let export_name = dependency_public_method_export_name(
        module_import_path,
        receiver_type,
        function.name.as_str(),
    );
    let visibility = render_dependency_bridge_visibility_prefix(&function.visibility);
    let mut rendered = format!("extern \"c\" fn {export_name}({ffi_params}){return_suffix}\n\n");
    rendered.push_str(&format!("{block_keyword} {receiver_type} {{\n"));
    rendered.push_str(&format!(
        "    {visibility}fn {}({method_params}){return_suffix} {{\n",
        function.name
    ));
    if function.return_type.is_some() {
        rendered.push_str(&format!("        return {export_name}({forwarded_args})\n"));
    } else {
        rendered.push_str(&format!("        {export_name}({forwarded_args})\n"));
    }
    rendered.push_str("    }\n}");
    Some(rendered)
}

/// Binds one imported associated function under the local name a consumer
/// imports it by.
///
/// `Thing.make(...)` needs an `impl` block, but a bare or renamed use
/// (`use dep.Thing.make as make_thing`, `use dep.Thing.{make}`) calls
/// `make_thing(40)` directly and names no member at all. That call is a plain
/// callable value, so the bridge binds the same export symbol as a `const`,
/// exactly as a bridged free function does.
pub(crate) fn render_imported_dependency_associated_function_local_alias(
    module_import_path: &[String],
    type_name: &str,
    function: &FunctionDecl,
    contents: &str,
    local_name: &str,
) -> Option<String> {
    if !supports_dependency_public_method_import_bridge(function) {
        return None;
    }
    let export_name =
        dependency_public_method_export_name(module_import_path, type_name, function.name.as_str());
    if function_has_parameter_defaults(function) {
        return Some(render_defaulted_callable_forwarder(
            local_name,
            &export_name,
            function,
            contents,
        ));
    }
    let callable_type = render_dependency_bridge_callable_type(function, contents);
    Some(format!(
        "const {local_name}: {callable_type} = {export_name}"
    ))
}

/// Renders the consumer-side forwarder of one imported method.
///
/// `block_keyword` is the `impl`/`extend` block the forwarder declares and
/// `receiver_type` is what that block targets and what the `extern "c"` symbol
/// takes as its receiver parameter.
fn render_imported_dependency_method_forwarder(
    module_import_path: &[String],
    block_keyword: &str,
    receiver_type: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_method_import_bridge(function) {
        return None;
    }
    let Some(receiver_kind) = dependency_bridge_receiver_kind(function) else {
        return render_imported_dependency_associated_function_forwarder(
            module_import_path,
            block_keyword,
            receiver_type,
            function,
            contents,
        );
    };
    let ffi_params =
        render_dependency_bridge_method_ffi_param_list(receiver_type, function, contents);
    let method_params =
        render_dependency_bridge_method_param_list_with_defaults(function, contents)?;
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let export_name = dependency_public_method_export_name(
        module_import_path,
        receiver_type,
        function.name.as_str(),
    );
    let visibility = render_dependency_bridge_visibility_prefix(&function.visibility);
    let mut rendered = format!("extern \"c\" fn {export_name}({ffi_params}){return_suffix}\n\n");
    rendered.push_str(&format!("{block_keyword} {receiver_type} {{\n"));
    rendered.push_str(&format!(
        "    {visibility}fn {}({method_params}){return_suffix} {{\n",
        function.name
    ));
    let forwarded_args = render_dependency_bridge_method_arg_list(
        &render_dependency_bridge_ffi_receiver_arg("self", Some(receiver_kind)),
        function,
    );
    if function.return_type.is_some() {
        rendered.push_str(&format!("        return {export_name}({forwarded_args})\n"));
    } else {
        rendered.push_str(&format!("        {export_name}({forwarded_args})\n"));
    }
    rendered.push_str("    }\n}");
    Some(rendered)
}

/// Renders the exporting package's bridge body for one associated function.
///
/// A receiver-bearing method is reached as `receiver.method(...)`, so the
/// wrapper can call the original. An associated function is reached as
/// `Type.method(...)`, and that spelling resolves for a struct target only: a
/// builtin target (`extend Int { pub fn answer() -> Int }`) has no type-name
/// callee the backend can lower, and there is no receiver value to call it on
/// either (a `Char`/`Bytes`/`F64` has no literal the bridge could write).
/// The wrapper therefore carries the function's own body, copied from the
/// exporting package's source: the body is compiled in the package that declares
/// it, so every name it writes still resolves, and the exported symbol needs no
/// call spelling at all.
fn render_dependency_public_associated_function_export_wrapper(
    module_import_path: &[String],
    type_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_method_export_bridge(function) {
        return None;
    }
    let body = function.body.as_ref()?;
    let params = render_dependency_bridge_param_list(function, contents);
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let body_source = span_text(contents, body.span);
    let body_source = body_source.trim();
    if body_source.is_empty() {
        return None;
    }
    let export_name =
        dependency_public_method_export_name(module_import_path, type_name, function.name.as_str());
    Some(format!(
        "extern \"c\" pub fn {export_name}({params}){return_suffix} {body_source}"
    ))
}

pub(crate) fn render_dependency_public_method_export_wrapper(
    module_import_path: &[String],
    struct_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    if !supports_dependency_public_method_export_bridge(function) {
        return None;
    }
    let Some(receiver_kind) = dependency_bridge_receiver_kind(function) else {
        return render_dependency_public_associated_function_export_wrapper(
            module_import_path,
            struct_name,
            function,
            contents,
        );
    };
    let ffi_params =
        render_dependency_bridge_method_ffi_param_list(struct_name, function, contents);
    let regular_args = render_dependency_bridge_arg_list(function);
    let method_call_args = if regular_args.is_empty() {
        "()".to_owned()
    } else {
        format!("({regular_args})")
    };
    let receiver_name = match receiver_kind {
        ReceiverKind::Mutable | ReceiverKind::Exclusive => "bridge_receiver",
        ReceiverKind::ReadOnly | ReceiverKind::Shared | ReceiverKind::Move => "receiver",
    };
    let return_suffix = render_dependency_bridge_return_suffix(function, contents);
    let export_name = dependency_public_method_export_name(
        module_import_path,
        struct_name,
        function.name.as_str(),
    );
    let mut rendered =
        format!("extern \"c\" pub fn {export_name}({ffi_params}){return_suffix} {{\n");
    if matches!(
        receiver_kind,
        ReceiverKind::Mutable | ReceiverKind::Exclusive
    ) {
        // A `var self` method needs an assignable receiver place, and the
        // bridge's `receiver` binding is one that may not be written. Rebinding
        // it as a `var` gives the call a writable place; a pointer is a plain
        // copy, so this rebinding owns nothing and its scope exit destroys
        // nothing.
        rendered.push_str("    var bridge_receiver = receiver\n");
    }
    let call = render_dependency_bridge_ffi_method_call(
        receiver_name,
        Some(receiver_kind),
        function.name.as_str(),
        &method_call_args,
    );
    if function.return_type.is_some() {
        rendered.push_str(&format!("    return {call}\n"));
    } else {
        rendered.push_str(&format!("    {call}\n"));
    }
    rendered.push('}');
    Some(rendered)
}

fn render_dependency_bridge_param_list(function: &FunctionDecl, contents: &str) -> String {
    function
        .params
        .iter()
        .filter_map(|param| match param {
            Param::Regular { name, ty, .. } => {
                Some(format!("{name}: {}", span_text(contents, ty.span).trim()))
            }
            Param::Receiver { .. } => None,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether any parameter of a declared function carries a default value.
///
/// A defaulted parameter lets the caller omit the argument, so a consumer-side
/// callable that is a `const` (a plain callable value) cannot carry it: the
/// value's type has no defaults, and the call is rejected for arity before the
/// exporting package is ever reached. Any shape that must keep defaults on the
/// consumer side is therefore rendered as a real function instead.
pub(crate) fn function_has_parameter_defaults(function: &FunctionDecl) -> bool {
    function.params.iter().any(|param| {
        matches!(
            param,
            Param::Regular {
                default: Some(_),
                ..
            }
        )
    })
}

/// Renders the parameter list a consumer-side forwarder declares, keeping each
/// parameter's default value.
///
/// The `extern "c"` declaration and the exported wrapper keep the defaultless
/// list from [`render_dependency_bridge_param_list`]: the default is an argument
/// the caller may omit, not part of the ABI. The forwarder that is the callable
/// the consumer writes against is the one place the default must survive, so it
/// is rendered separately here.
fn render_dependency_bridge_param_list_with_defaults(
    function: &FunctionDecl,
    contents: &str,
) -> String {
    function
        .params
        .iter()
        .filter_map(|param| match param {
            Param::Regular {
                name, ty, default, ..
            } => {
                let mut rendered = format!("{name}: {}", span_text(contents, ty.span).trim());
                if let Some(default) = default {
                    rendered.push_str(" = ");
                    rendered.push_str(span_text(contents, default.span).trim());
                }
                Some(rendered)
            }
            Param::Receiver { .. } => None,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The type the consumer binds one bridged function to.
///
/// The return type is rendered with the same spelling the return suffix uses, so
/// the `const <name>: <callable>` declaration and the `extern "c" fn` it binds
/// have one type. A function written without `-> …` returns `Void`, exactly as
/// [`Ty::from_function`] types it, so the absent return type is spelled `Void`
/// rather than left out: a callable type is never rendered without a return.
fn render_dependency_bridge_callable_type(function: &FunctionDecl, contents: &str) -> String {
    let params = function
        .params
        .iter()
        .filter_map(|param| match param {
            Param::Regular { ty, .. } => Some(span_text(contents, ty.span).trim().to_owned()),
            Param::Receiver { .. } => None,
        })
        .collect::<Vec<_>>()
        .join(", ");
    let return_ty = function
        .return_type
        .as_ref()
        .map(|ty| span_text(contents, ty.span).trim().to_owned())
        .unwrap_or_else(|| IMPLICIT_RETURN_TYPE.to_owned());
    format!("({params}) -> {return_ty}")
}

fn dependency_bridge_receiver_kind(function: &FunctionDecl) -> Option<ReceiverKind> {
    match function.params.first()? {
        Param::Receiver { kind, .. } => Some(*kind),
        Param::Regular { .. } => None,
    }
}

/// The block-method parameter list, keeping regular parameters' defaults.
///
/// A method's defaults live on the block method the consumer's method lookup
/// resolves against (`impl Thing { pub fn open(self, port: Int = 80) }`), while
/// the `extern "c"` symbol it forwards to stays defaultless.
fn render_dependency_bridge_method_param_list_with_defaults(
    function: &FunctionDecl,
    contents: &str,
) -> Option<String> {
    let receiver =
        render_dependency_bridge_receiver_text(dependency_bridge_receiver_kind(function)?);
    let regular_params = render_dependency_bridge_param_list_with_defaults(function, contents);
    if regular_params.is_empty() {
        Some(receiver.to_owned())
    } else {
        Some(format!("{receiver}, {regular_params}"))
    }
}

fn render_dependency_bridge_method_ffi_param_list(
    struct_name: &str,
    function: &FunctionDecl,
    contents: &str,
) -> String {
    let receiver_kind = dependency_bridge_receiver_kind(function);
    let regular_params = render_dependency_bridge_param_list(function, contents);
    let receiver = render_dependency_bridge_ffi_receiver(struct_name, receiver_kind);
    if regular_params.is_empty() {
        receiver
    } else {
        format!("{receiver}, {regular_params}")
    }
}

/// The bridge receiver parameter, spelled as the pointer the method actually needs.
///
/// A `self` / `var self` receiver is a *reference* to the caller's place, so
/// the bridge must hand the callee that place rather than a copy: a by-value
/// receiver parameter would make the wrapper a second owner, and a type with a
/// `Drop` implementation would be destroyed when the wrapper returns -- the
/// destructor then tears down the record the caller is still holding. Only a
/// `move self` receiver owns the value, so only it still crosses by value.
pub(crate) fn render_dependency_bridge_ffi_receiver(
    struct_name: &str,
    receiver_kind: Option<ReceiverKind>,
) -> String {
    match receiver_kind {
        Some(ReceiverKind::Mutable) | Some(ReceiverKind::Exclusive) => {
            format!("receiver: *mut {struct_name}")
        }
        Some(ReceiverKind::ReadOnly) | Some(ReceiverKind::Shared) => {
            format!("receiver: *const {struct_name}")
        }
        Some(ReceiverKind::Move) | None => format!("receiver: {struct_name}"),
    }
}

/// The expression a bridge body passes as the receiver argument.
///
/// The parameter is `self` on the forwarding side and `receiver` on the
/// exporting side, and a reference receiver needs its address taken.
pub(crate) fn render_dependency_bridge_ffi_receiver_arg(
    name: &str,
    receiver_kind: Option<ReceiverKind>,
) -> String {
    match receiver_kind {
        Some(ReceiverKind::Mutable)
        | Some(ReceiverKind::Exclusive)
        | Some(ReceiverKind::ReadOnly)
        | Some(ReceiverKind::Shared) => {
            format!("unsafe {{ &{name} }}")
        }
        Some(ReceiverKind::Move) | None => name.to_owned(),
    }
}

/// The receiver text a bridge body calls the method through.
///
/// A pointer receiver is dereferenced and the whole call happens inside
/// `unsafe`; a by-value `move self` receiver is called directly.
pub(crate) fn render_dependency_bridge_ffi_method_call(
    name: &str,
    receiver_kind: Option<ReceiverKind>,
    method: &str,
    args: &str,
) -> String {
    match receiver_kind {
        Some(ReceiverKind::Mutable)
        | Some(ReceiverKind::Exclusive)
        | Some(ReceiverKind::ReadOnly)
        | Some(ReceiverKind::Shared) => {
            format!("unsafe {{ (*{name}).{method}{args} }}")
        }
        Some(ReceiverKind::Move) | None => format!("{name}.{method}{args}"),
    }
}

fn render_dependency_bridge_method_arg_list(receiver: &str, function: &FunctionDecl) -> String {
    let regular_args = render_dependency_bridge_arg_list(function);
    if regular_args.is_empty() {
        receiver.to_owned()
    } else {
        format!("{receiver}, {regular_args}")
    }
}

fn render_dependency_bridge_arg_list(function: &FunctionDecl) -> String {
    function
        .params
        .iter()
        .filter_map(|param| match param {
            Param::Regular { name, .. } => Some(name.clone()),
            Param::Receiver { .. } => None,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The return type a function written without `-> …` returns.
///
/// `Ty::from_function` types such a function `Ty::Builtin(BuiltinType::Void)`,
/// and `Ty` displays that builtin as `Void`, so every bridge renderer spells
/// the absent return type `Void`. Rendering it as nothing (or as `()`) here
/// while [`render_dependency_bridge_callable_type`] renders the same function
/// another way gave the consumer a `const` whose type disagreed with the
/// `extern "c" fn` it bound, and every call failed with
/// ``global value has type mismatch: expected `(String) -> ()`, found
/// `(String) -> Void```.
pub(crate) const IMPLICIT_RETURN_TYPE: &str = "Void";

fn render_dependency_bridge_return_suffix(function: &FunctionDecl, contents: &str) -> String {
    format!(
        " -> {}",
        function
            .return_type
            .as_ref()
            .map(|ty| span_text(contents, ty.span).trim().to_owned())
            .unwrap_or_else(|| IMPLICIT_RETURN_TYPE.to_owned())
    )
}

fn render_dependency_bridge_receiver_text(kind: ReceiverKind) -> &'static str {
    match kind {
        ReceiverKind::ReadOnly => "self",
        ReceiverKind::Shared => "&self",
        ReceiverKind::Mutable => "var self",
        ReceiverKind::Exclusive => "&mut self",
        ReceiverKind::Move => "move self",
    }
}

/// Declares one imported dependency destructor bridge and the `impl Drop` that
/// forwards this package's destructor call to it.
///
/// The exporting package owns the destructor body and exports it under
/// `__ql_bridge_drop_<module>_<type>`. This package cannot name that body as
/// a method — a destructor is not callable — so it declares the symbol and
/// writes an ordinary local `impl Drop` whose only job is to consume the value.
/// Declaring the `impl` locally is what makes the importing package's own MIR,
/// borrow checks and drop glue see a local destructor at all.
pub(crate) fn render_dependency_drop_forwarder(
    module_import_path: &[String],
    type_name: &str,
    local_name: &str,
) -> Option<String> {
    let export_name = dependency_drop_export_name(module_import_path, type_name);
    Some(format!(
        "extern \"c\" fn {export_name}(receiver: {local_name}) -> Void\n\n\
         impl Drop for {local_name} {{\n\
         \x20   fn drop(move self) -> Void {{\n\
         \x20       {export_name}(self)\n\
         \x20       return\n\
         \x20   }}\n\
         }}"
    ))
}

/// Renders the exporting package's destructor bridge body.
///
/// `receiver` is a moved-in value, so the body only has to bind it: the
/// local's scope end runs the package's own `impl Drop` for the type.
pub(crate) fn render_dependency_drop_export_wrapper(
    module_import_path: &[String],
    type_name: &str,
) -> Option<String> {
    let export_name = dependency_drop_export_name(module_import_path, type_name);
    Some(format!(
        "extern \"c\" pub fn {export_name}(receiver: {type_name}) -> Void {{\n\
         \x20   let owned: {type_name} = receiver\n\
         \x20   return\n\
         }}"
    ))
}

pub(crate) fn render_dependency_bridge_visibility_prefix(visibility: &Visibility) -> &'static str {
    match visibility {
        Visibility::Private => "",
        Visibility::Public => "pub ",
    }
}

pub(crate) fn span_text(source: &str, span: ql_span::Span) -> String {
    source
        .get(span.start..span.end)
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
#[path = "dependency_bridge_names_tests.rs"]
mod tests;
