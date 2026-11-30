use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{internal_compiler_error, panic_message};

#[test]
fn panic_payload_is_collapsed_into_one_diagnostic_line() {
    let payload = catch_unwind(AssertUnwindSafe(|| panic!("first line\n  second   line")))
        .expect_err("the probe closure should panic");
    assert_eq!(panic_message(payload.as_ref()), "first line second line");
}

#[test]
fn internal_compiler_error_names_itself_and_points_at_the_file_start() {
    let diagnostic = internal_compiler_error("boom");
    assert_eq!(diagnostic.message, "internal compiler error: boom");
    assert_eq!(diagnostic.labels.len(), 1);
    assert_eq!(diagnostic.labels[0].span, ql_span::Span::new(0, 0));
}

#[test]
fn guarded_analysis_turns_a_panic_into_a_diagnostic() {
    let result = super::guarded_analysis(|| -> u8 { panic!("aggregate lowering exploded") });
    let diagnostic = result.expect_err("a panicking analysis step should be reported");
    assert_eq!(
        diagnostic.message,
        "internal compiler error: aggregate lowering exploded"
    );
}

#[test]
fn guarded_analysis_passes_plain_values_through() {
    assert_eq!(super::guarded_analysis(|| 7u8).ok(), Some(7));
}
