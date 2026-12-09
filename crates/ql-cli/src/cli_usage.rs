use crate::cli_version::CLI_VERSION;

pub(crate) fn print_usage() {
    eprintln!("Qlang CLI {}", CLI_VERSION);
    eprintln!("usage:");
    eprintln!("  ql --version");
    eprintln!("  ql version");
    eprintln!("  ql check <file-or-dir> [--sync-interfaces] [--json] [--include-ui-negatives]");
    eprintln!(
        "  ql build <file-or-dir> [--emit llvm-ir|asm|obj|exe|dylib|staticlib] [--profile debug|release|--release] [--package <name>] [--lib|--bin <name>|--target <path>] [--link-input <path>]... [--link-arg <arg>]... [--stack-size <bytes>] [--list] [-o <output>] [--emit-interface] [--header] [--header-surface exports|imports|both] [--header-output <output>] [--json] [--keep-codegen] [--frontend rust|selfhost] [--qlf <path>] [--stdlib=next]"
    );
    eprintln!(
        "  ql run <file-or-dir> [--profile debug|release|--release] [--package <name>] [--bin <name>|--target <path>] [--link-input <path>]... [--list] [--json] [--keep-codegen] [--stdlib=next] [-- <args...>]"
    );
    eprintln!(
        "  ql test <file-or-dir> [--profile debug|release|--release] [--package <name>] [--target <tests/...ql>] [--link-input <path>]... [--link-arg <arg>]... [--list] [--filter <substring>] [--json] [--keep-codegen] [--stdlib=next]"
    );
    eprintln!(
        "  ql project targets [file-or-dir] [--package <name>] [--lib|--bin <name>|--target <path>] [--json]"
    );
    eprintln!("  ql project status [file-or-dir] [--package <name>] [--json]");
    eprintln!("  ql project target add [file-or-dir] [--package <name>] --bin <name>");
    eprintln!("  ql project graph [file-or-dir] [--package <name>] [--json]");
    eprintln!("  ql project dependents [file-or-dir] [--name <package>|--package <name>] [--json]");
    eprintln!(
        "  ql project dependencies [file-or-dir] [--name <package>|--package <name>] [--json]"
    );
    eprintln!("  ql project lock [file-or-dir] [--check] [--json]");
    eprintln!("  ql project init [dir] [--workspace] [--name <package>] [--stdlib <path>|next]");
    eprintln!("  ql project add [file-or-dir] --name <package> [--dependency <package> ...]");
    eprintln!("  ql project add [file-or-dir] --existing <file-or-dir>");
    eprintln!("  ql project remove [file-or-dir] --name <package> [--cascade]");
    eprintln!(
        "  ql project add-dependency [file-or-dir] [--package <name>] (--name <package> | --path <file-or-dir>)"
    );
    eprintln!(
        "  ql project remove-dependency [file-or-dir] [--package <name>] [--name <package>] [--all]"
    );
    eprintln!(
        "  ql project emit-interface [file-or-dir] [--package <name>] [-o <output>] [--changed-only] [--check]"
    );
    eprintln!("  ql ffi header <file> [--surface exports|imports|both] [-o <output>]");
    eprintln!("  ql fmt <file> [--write]");
    eprintln!("  ql fix --async <file-or-dir> [--write]");
    eprintln!("  ql mir <file>");
    eprintln!("  ql ownership <file>");
    eprintln!("  ql runtime <file>");
    eprintln!();
    eprintln!(
        "  --link-input <path> is accepted by build, run, and test; repeat it to pass extra static libraries or object files (for example the ql-runtime fiber ABI library) to the linker"
    );
    eprintln!(
        "  --link-arg <arg> is forwarded verbatim to the system linker used for host executables; build and test both accept it, repeat it for multiple arguments"
    );
    eprintln!(
        "  host executables reserve a 16 MiB main-thread stack by default; --stack-size <bytes> overrides it (0 restores the 2 MiB PE default), and a stack argument passed via --link-arg takes precedence"
    );
    eprintln!(
        "  --keep-codegen keeps this build's codegen intermediates under `<output_dir>/.tmp/<pid>.<nanos>/` instead of deleting them after a successful build; when a build fails its preserved intermediates are moved to the OS temp directory instead of staying in the project tree"
    );
    eprintln!(
        "  --stdlib=next selects the next-generation `stdlib2/` standard library for `ql build`, `ql run`, and `ql test`; QLANG_STDLIB=next is the environment fallback, and `ql project init --stdlib next` records the stdlib2 root; without it the compiler keeps using the current `stdlib/`"
    );
    eprintln!(
        "  --include-ui-negatives makes `ql check <dir>` analyse `tests/ui` negative fixtures; file-mode checks skip them by default so intentional UI compile errors do not widen the check baseline"
    );
}
