use super::*;

fn parse(args: &[&str]) -> Result<BuildCliOptions, u8> {
    parse_build_args(&mut args.iter().map(|arg| arg.to_string()))
}

#[test]
fn parse_build_args_accepts_json_list_emit_interface_and_output() {
    let options = parse(&[
        "--json",
        "--list",
        "--emit-interface",
        "--emit",
        "obj",
        "--output",
        "out/app.o",
    ])
    .expect("build args should parse");

    assert!(options.json);
    assert!(options.list);
    assert!(options.emit_interface);
    assert!(options.emit_overridden);
    assert!(matches!(options.build_options.emit, BuildEmit::Object));
    assert_eq!(
        options.build_options.output.as_deref(),
        Some(Path::new("out/app.o"))
    );
}

#[test]
fn parse_build_args_accepts_keep_codegen() {
    let default_options = parse(&[]).expect("build args should parse");
    assert!(!default_options.build_options.keep_codegen);

    let options = parse(&["--keep-codegen"]).expect("build args should parse");
    assert!(options.build_options.keep_codegen);
}

#[test]
fn parse_build_args_accepts_repeated_link_inputs() {
    let options = parse(&[
        "--link-input",
        "target/runtime/libql_runtime.a",
        "--link-input",
        "target/runtime/extra.lib",
    ])
    .expect("build args should parse");

    assert_eq!(
        options.link_inputs,
        vec![
            std::path::PathBuf::from("target/runtime/libql_runtime.a"),
            std::path::PathBuf::from("target/runtime/extra.lib"),
        ]
    );
}

#[test]
fn parse_build_args_rejects_link_input_without_value() {
    assert!(parse(&["--link-input"]).is_err());
}

#[test]
fn parse_build_args_rejects_conflicting_profile_options() {
    assert!(parse(&["--release", "--profile", "debug"]).is_err());
}

#[test]
fn parse_build_args_accepts_repeated_link_args() {
    let options = parse(&[
        "--link-arg",
        "/STACK:8388608",
        "--link-arg=-Wl,--gc-sections",
    ])
    .expect("build args should parse");

    assert_eq!(
        options.build_options.toolchain.link_args,
        vec!["/STACK:8388608".to_owned(), "-Wl,--gc-sections".to_owned()]
    );
}

#[test]
fn parse_build_args_accepts_host_stack_size() {
    let options = parse(&["--stack-size", "33554432"]).expect("build args should parse");
    assert_eq!(
        options.build_options.toolchain.host_stack_bytes,
        Some(33_554_432)
    );

    let options = parse(&["--stack-size=0"]).expect("build args should parse");
    assert_eq!(options.build_options.toolchain.host_stack_bytes, Some(0));
}

#[test]
fn parse_build_args_rejects_invalid_host_stack_size() {
    assert!(parse(&["--stack-size", "8MiB"]).is_err());
    assert!(parse(&["--stack-size"]).is_err());
}
