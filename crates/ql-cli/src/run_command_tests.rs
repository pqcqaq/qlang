use super::*;

fn parse(args: &[&str]) -> Result<RunCliOptions, u8> {
    parse_run_args(&mut args.iter().map(|arg| arg.to_string()))
}

#[test]
fn parse_run_args_accepts_json_list_profile_and_program_args() {
    let options = parse(&[
        "app",
        "--json",
        "--list",
        "--profile",
        "release",
        "--",
        "--user-flag",
    ])
    .expect("run args should parse");

    assert_eq!(options.path, "app");
    assert!(options.json);
    assert!(options.list);
    assert!(options.profile_overridden);
    assert!(matches!(options.profile, BuildProfile::Release));
    assert_eq!(options.program_args, vec!["--user-flag".to_owned()]);
}

#[test]
fn parse_run_args_accepts_keep_codegen() {
    let default_options = parse(&["app"]).expect("run args should parse");
    assert!(!default_options.keep_codegen);

    let options = parse(&["app", "--keep-codegen"]).expect("run args should parse");
    assert!(options.keep_codegen);
}

#[test]
fn parse_run_args_accepts_repeated_link_inputs() {
    let options = parse(&[
        "app",
        "--link-input",
        "target/runtime/libql_runtime.a",
        "--link-input",
        "target/runtime/extra.lib",
    ])
    .expect("run args should parse");

    assert_eq!(
        options.link_inputs,
        vec![
            std::path::PathBuf::from("target/runtime/libql_runtime.a"),
            std::path::PathBuf::from("target/runtime/extra.lib"),
        ]
    );
}

#[test]
fn parse_run_args_rejects_link_input_without_value() {
    assert!(parse(&["app", "--link-input"]).is_err());
}
