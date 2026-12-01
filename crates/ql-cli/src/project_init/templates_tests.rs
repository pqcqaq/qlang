use super::*;

#[test]
fn default_templates_are_minimal_runnable_sources() {
    assert!(default_package_source().contains("pub fn run() -> Int"));
    assert_eq!(
        default_package_main_source(),
        "fn main() -> Int {\n    return 0\n}\n"
    );
    assert_eq!(
        default_package_test_source(),
        "fn main() -> Int {\n    return 0\n}\n"
    );
}

#[test]
fn stdlib_templates_exercise_core_option_result_and_array_dependencies() {
    let stdlib_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib");
    let sources = stdlib_package_sources(&stdlib_root)
        .expect("repo stdlib starter template should be readable");
    let lib = sources.package_source;
    let main = sources.main_source;
    let smoke = sources.test_source;

    assert!(lib.contains("use std.core.clamp as clamp"));
    assert!(lib.contains("use std.core.sum as sum"));
    assert!(lib.contains("use std.option.Option as Option"));
    assert!(lib.contains("use std.option.unwrap_or as unwrap_or"));
    assert!(lib.contains("use std.result.Result as Result"));
    assert!(lib.contains("use std.result.error_to_option as error_to_option"));
    assert!(lib.contains("use std.result.ok_or as ok_or"));
    assert!(lib.contains("use std.result.to_option as to_option"));
    assert!(lib.contains("use std.array.at as at"));
    assert!(lib.contains("use std.array.contains as contains"));
    assert!(lib.contains("use std.array.count as count"));
    assert!(lib.contains("use std.option.unwrap_or as unwrap_or"));
    assert!(lib.contains("let first_value: Int = unwrap_or(at([2, 3, 4], 0), 0)"));
    assert!(lib.contains("let repeated: [Int; 3] = [1; 3]"));
    assert!(lib.contains("let option_value: Option[Int] = Option.Some(42)"));
    assert!(lib.contains("let missing: Option[Int] = Option.None"));
    assert!(main.contains("use std.array.all as all"));
    assert!(main.contains("use std.array.contains as contains"));
    assert!(main.contains("use std.option.Option as Option"));
    assert!(main.contains("use std.result.Result as Result"));
    assert!(main.contains("use std.result.to_option as to_option"));
    assert!(main.contains("use std.result.unwrap_ok_or as unwrap_ok_or"));
    assert!(main.contains("let repeated_enabled: [Bool; 3] = [unwrap_or(enabled, false); 3]"));
    assert!(!main.contains("some_bool"));
    assert!(!main.contains("ok_bool"));
    assert!(!lib.contains("repeat3_array"));
    assert!(!lib.contains("reverse3_array"));
    assert!(!lib.contains("unwrap_result_or as result_unwrap_result_or"));
    assert!(!lib.contains("use std.core.clamp_int"));
    assert!(!lib.contains("use std.array.repeat_array"));
    assert!(!lib.contains("use std.array.sum_int_array"));
    assert!(!lib.contains("use std.option.some as option_some"));
    assert!(smoke.contains("use std.option.Option as Option"));
    assert!(smoke.contains("use std.result.Result as Result"));
    assert!(smoke.contains("use std.result.ok_or as ok_or"));
    assert!(smoke.contains("use std.result.to_option as to_option"));
    assert!(smoke.contains("use std.array.len as len"));
    assert!(smoke.contains("use std.array.reverse as reverse"));
    assert!(smoke.contains("use std.core.sum as sum"));
    assert!(smoke.contains("use std.test.assert_eq as assert_eq"));
    assert!(smoke.contains("use std.test.assert_err as assert_err"));
    assert!(smoke.contains("use std.test.assert_none as assert_none"));
    assert!(smoke.contains("use std.test.assert_ok as assert_ok"));
    assert!(smoke.contains("use std.test.assert_some as assert_some"));
    assert!(!smoke.contains("expect_"));
    assert!(smoke.contains("let numbers: [Int; 3] = [1, 2, 3]"));
    assert!(smoke.contains("let repeated: [Int; 3] = [2; 3]"));
    assert!(smoke.contains("let reversed: [Int; 3] = reverse(numbers)"));
    assert!(smoke.contains("let option_value: Option[Int] = Option.Some(sum(numbers))"));
    assert!(smoke.contains("let missing: Option[Int] = Option.None"));
    assert!(smoke.contains("let result_value: Result[Int, Int] = ok_or(option_value, 9)"));
    assert!(smoke.contains("let failed: Result[Int, Int] = ok_or(missing, 4)"));
    assert!(smoke.contains("let total = clamp(unwrap_or(to_option(result_value), 0), 0, 10)"));
    assert!(smoke.contains("if assert_eq(total, 6) != 0 { return 1 }"));
    assert!(smoke.contains("if assert_some(option_value) != 0 { return 7 }"));
    assert!(smoke.contains("if assert_none(missing) != 0 { return 8 }"));
    assert!(smoke.contains("if assert_ok(result_value) != 0 { return 9 }"));
    assert!(smoke.contains("if assert_err(failed) != 0 { return 10 }"));
    assert!(smoke.contains("if assert_none(option_value) != 1 { return 11 }"));
    assert!(smoke.contains("if assert_some(missing) != 1 { return 12 }"));
    assert!(smoke.contains("if assert_ok(failed) != 1 { return 13 }"));
    assert!(smoke.contains("if assert_err(result_value) != 1 { return 14 }"));
    assert!(smoke.contains("return assert_eq(total, 6)"));
    assert!(!smoke.contains("result_error_to_option"));
}
