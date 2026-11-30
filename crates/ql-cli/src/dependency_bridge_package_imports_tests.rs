use ql_parser::parse_source;

use super::*;

fn core_module_path() -> Vec<String> {
    vec!["std".to_owned(), "core".to_owned()]
}

#[test]
fn module_import_aliases_reports_explicit_alias() {
    let source =
        "use std.core as stdlib\n\nfn main() -> Int {\n    return stdlib.max_int(1, 2)\n}\n";
    let module = parse_source(source).unwrap();

    assert_eq!(
        module_import_aliases(&module, &core_module_path()),
        vec!["stdlib".to_owned()]
    );
}

#[test]
fn module_import_aliases_falls_back_to_the_last_segment() {
    let source = "use std.core\n\nfn main() -> Int {\n    return core.max_int(1, 2)\n}\n";
    let module = parse_source(source).unwrap();

    assert_eq!(
        module_import_aliases(&module, &core_module_path()),
        vec!["core".to_owned()]
    );
}

#[test]
fn module_import_aliases_ignores_grouped_and_other_imports() {
    let source = "use std.core.{max_int}\nuse std.option as option\n\nfn main() -> Int {\n    return max_int(1, 2)\n}\n";
    let module = parse_source(source).unwrap();

    assert!(module_import_aliases(&module, &core_module_path()).is_empty());
    assert_eq!(
        module_import_aliases(&module, &vec!["std".to_owned(), "other".to_owned()]),
        Vec::<String>::new()
    );
}

#[test]
fn module_import_aliases_reports_every_alias_of_one_module() {
    let source = "use std.core as core\nuse std.core as numbers\n\nfn main() -> Int {\n    return core.max_int(numbers.max_int(1, 2), 3)\n}\n";
    let module = parse_source(source).unwrap();

    assert_eq!(
        module_import_aliases(&module, &core_module_path()),
        vec!["core".to_owned(), "numbers".to_owned()]
    );
}

#[test]
fn collect_qualified_symbol_references_spans_the_whole_member_read() {
    let source = "use std.core as core\n\nfn main() -> Int {\n    let larger = core.max_int(1, 2)\n    let apply = core.max_int\n    return larger + apply(3, 4)\n}\n";
    let module = parse_source(source).unwrap();
    let aliases = module_import_aliases(&module, &core_module_path());

    let references = collect_qualified_symbol_references(&module, &aliases, "max_int");

    assert_eq!(references.len(), 2);
    for span in references {
        assert_eq!(&source[span.start..span.end], "core.max_int");
    }
}

#[test]
fn collect_qualified_symbol_references_walks_nested_bodies() {
    let source = "use std.core as core\n\nfn outer(value: Int) -> Int {\n    var total = value\n    while total < 10 {\n        total = total + core.max_int(total, 1)\n    }\n    if total > 100 {\n        return core.max_int(0, 0)\n    }\n    return total\n}\n";
    let module = parse_source(source).unwrap();
    let aliases = module_import_aliases(&module, &core_module_path());

    let references = collect_qualified_symbol_references(&module, &aliases, "max_int");

    assert_eq!(references.len(), 2);
    for span in references {
        assert_eq!(&source[span.start..span.end], "core.max_int");
    }
}

#[test]
fn collect_qualified_symbol_references_ignores_other_symbols_and_other_aliases() {
    let source = "use std.core as core\n\nfn main() -> Int {\n    let a = core.min_int(1, 2)\n    let b = option.max_int(1, 2)\n    return a + b\n}\n";
    let module = parse_source(source).unwrap();
    let aliases = module_import_aliases(&module, &core_module_path());

    assert!(collect_qualified_symbol_references(&module, &aliases, "max_int").is_empty());
}

#[test]
fn collect_qualified_symbol_references_skips_a_member_on_a_local_binding() {
    let source = "use std.core as core\n\nfn main() -> Int {\n    let core = value()\n    return core.max_int\n}\n\nfn value() -> Int {\n    return 1\n}\n";
    let module = parse_source(source).unwrap();
    let aliases = module_import_aliases(&module, &core_module_path());

    assert!(collect_qualified_symbol_references(&module, &aliases, "max_int").is_empty());
}
