use super::*;

#[test]
fn run_build_options_always_requests_executable_output() {
    let options = run_build_options(BuildProfile::Release, true);

    assert!(matches!(options.emit, BuildEmit::Executable));
    assert!(matches!(options.profile, BuildProfile::Release));
    assert!(options.keep_codegen);

    let quiet_options = run_build_options(BuildProfile::Debug, false);
    assert!(!quiet_options.keep_codegen);
}
