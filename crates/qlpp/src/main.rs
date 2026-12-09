//! `qlpp` 命令行：把 `.ql` 源文件跑一遍预处理器。
//!
//! ```text
//! qlpp <in.ql> [-I dir]... [--emit sourcemap|text|both] [-o out]
//! ```
//!
//! 退出码：0 成功；1 预处理失败（诊断已写到 stderr）；2 命令行用法错误。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use qlpp::{preprocess_file, Options};

const USAGE: &str = "\
用法：qlpp <in.ql> [-I dir]... [--emit sourcemap|text|both] [-o out]

  -I dir                 追加头文件搜索目录（可重复）
  --emit <mode>          输出内容：text（默认）| sourcemap | both
                         注意：--emit both 需要配合 -o，源映射写到 <out>.map
  -o <out>               输出文件；缺省写到 stdout
  -h, --help             显示本帮助
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Emit {
    Text,
    SourceMap,
    Both,
}

struct Cli {
    input: PathBuf,
    include_dirs: Vec<PathBuf>,
    emit: Emit,
    output: Option<PathBuf>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.message);
            ExitCode::from(error.code)
        }
    }
}

#[derive(Debug)]
struct CliError {
    message: String,
    code: u8,
}

impl CliError {
    fn usage(message: impl Into<String>) -> Self {
        CliError {
            message: format!("{}\n\n{}", message.into(), USAGE),
            code: 2,
        }
    }

    fn runtime(message: impl Into<String>) -> Self {
        CliError {
            message: message.into(),
            code: 1,
        }
    }
}

fn run() -> Result<(), CliError> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let cli = parse_arguments(&arguments)?;
    let options = Options {
        include_dirs: cli.include_dirs.clone(),
        ..Options::default()
    };

    let result = preprocess_file(&cli.input, &options).map_err(|diagnostics| {
        let mut message = String::new();
        for diagnostic in &diagnostics {
            message.push_str(&diagnostic.render());
            message.push('\n');
        }
        CliError::runtime(message.trim_end().to_string())
    })?;

    let output = cli.output.as_deref();
    if let Some(path) = output {
        ensure_parent_dir(path)?;
    }
    match cli.emit {
        Emit::Text => write_output(output, &result.text)?,
        Emit::SourceMap => write_output(output, &result.sourcemap.to_json())?,
        Emit::Both => {
            let output = output.ok_or_else(|| {
                CliError::usage("--emit both 需要 -o 指定输出文件，源映射会写到 <out>.map")
            })?;
            write_output(Some(output), &result.text)?;
            write_output(Some(&sourcemap_path(output)), &result.sourcemap.to_json())?;
        }
    }
    Ok(())
}

/// `both` 模式下源映射的路径：`out.ql` → `out.ql.map`。
fn sourcemap_path(output: &Path) -> PathBuf {
    let mut path = output.as_os_str().to_owned();
    path.push(".map");
    PathBuf::from(path)
}

fn write_output(path: Option<&Path>, contents: &str) -> Result<(), CliError> {
    match path {
        Some(path) => fs::write(path, contents).map_err(|error| {
            CliError::runtime(format!(
                "无法写入输出文件 \"{}\"：{error}",
                path.to_string_lossy()
            ))
        }),
        None => {
            print!("{contents}");
            Ok(())
        }
    }
}

fn ensure_parent_dir(path: &Path) -> Result<(), CliError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| {
                CliError::runtime(format!(
                    "无法创建输出目录 {}：{error}",
                    parent.to_string_lossy()
                ))
            })?;
        }
    }
    Ok(())
}

fn parse_arguments(arguments: &[String]) -> Result<Cli, CliError> {
    let mut input: Option<PathBuf> = None;
    let mut include_dirs = Vec::new();
    let mut emit = Emit::Text;
    let mut output: Option<PathBuf> = None;

    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        match argument {
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            "-I" => {
                let directory = next_value(arguments, &mut index, "-I 需要一个目录参数")?;
                include_dirs.push(PathBuf::from(directory));
            }
            "-o" => {
                let path = next_value(arguments, &mut index, "-o 需要一个文件参数")?;
                output = Some(PathBuf::from(path));
            }
            "--emit" => {
                let mode = next_value(arguments, &mut index, "--emit 需要 text|sourcemap|both")?;
                emit = match mode.as_str() {
                    "text" => Emit::Text,
                    "sourcemap" => Emit::SourceMap,
                    "both" => Emit::Both,
                    other => {
                        return Err(CliError::usage(format!(
                            "无法识别的 --emit 取值 \"{other}\"，只支持 text|sourcemap|both"
                        )));
                    }
                };
            }
            _ if argument.starts_with("-I") && argument.len() > 2 => {
                include_dirs.push(PathBuf::from(&argument[2..]));
            }
            _ if argument.starts_with('-') && argument != "-" => {
                return Err(CliError::usage(format!("无法识别的命令行参数 \"{argument}\"")));
            }
            _ => {
                if input.is_some() {
                    return Err(CliError::usage(format!(
                        "只能指定一个输入文件，多余的参数 \"{argument}\""
                    )));
                }
                input = Some(PathBuf::from(argument));
            }
        }
        index += 1;
    }

    let input = input.ok_or_else(|| CliError::usage("缺少输入文件参数"))?;
    Ok(Cli {
        input,
        include_dirs,
        emit,
        output,
    })
}

fn next_value(arguments: &[String], index: &mut usize, message: &str) -> Result<String, CliError> {
    *index += 1;
    arguments
        .get(*index)
        .cloned()
        .ok_or_else(|| CliError::usage(message.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(list: &[&str]) -> Vec<String> {
        list.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parses_input_include_dirs_and_output() {
        let cli = parse_arguments(&arguments(&[
            "main.ql",
            "-I",
            "include",
            "-Ivendor",
            "--emit",
            "both",
            "-o",
            "out.ql",
        ]))
        .expect("参数应解析成功");
        assert_eq!(cli.input, PathBuf::from("main.ql"));
        assert_eq!(
            cli.include_dirs,
            vec![PathBuf::from("include"), PathBuf::from("vendor")]
        );
        assert_eq!(cli.emit, Emit::Both);
        assert_eq!(cli.output, Some(PathBuf::from("out.ql")));
    }

    #[test]
    fn defaults_to_text_emit_and_stdout() {
        let cli = parse_arguments(&arguments(&["main.ql"])).expect("参数应解析成功");
        assert_eq!(cli.emit, Emit::Text);
        assert!(cli.output.is_none());
    }

    #[test]
    fn rejects_unknown_emit_mode_and_missing_input() {
        assert!(parse_arguments(&arguments(&["main.ql", "--emit", "json"])).is_err());
        assert!(parse_arguments(&arguments(&["-I", "include"])).is_err());
        assert!(parse_arguments(&arguments(&["a.ql", "b.ql"])).is_err());
        assert!(parse_arguments(&arguments(&["main.ql", "--bogus"])).is_err());
    }

    #[test]
    fn maps_both_output_to_sidecar_sourcemap() {
        assert_eq!(
            sourcemap_path(Path::new("out/main.ql")),
            PathBuf::from("out/main.ql.map")
        );
    }
}
