#!/usr/bin/env python3
"""Contract check: host/ql_host.c must define every symbol of host/abi/host-v1.abi.

Parses the ABI spec (the single source of truth), expands its parameter DSL to C
parameter declarations, then requires an exact definition for every symbol in
host/ql_host.c: same return type, same parameter types and names, same order.

Exit codes: 0 = contract satisfied, 1 = mismatch (missing/extra/signature), 2 = usage.
Usage: python3 host/contract/check_abi.py [--abi PATH] [--source PATH] [-v]
"""

import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
ABI = REPO / "host" / "abi" / "host-v1.abi"
SOURCE = REPO / "host" / "ql_host.c"

# ABI DSL type token -> (C parameter tokens before name, bytes of trailing decl)
# Only the width-carrying forms need extra parameters; everything else is one
# int64_t argument.
EXPANSIONS = {
    "i64": ["int64_t {n}"],
    "ptr": ["int64_t {n}"],
    "bytes": ["const uint8_t *{n}", "int64_t {n}_len"],
    "buf": ["uint8_t *{n}", "int64_t {n}_cap"],
}


def die(msg):
    print("check_abi: " + msg, file=sys.stderr)
    sys.exit(1)


def parse_abi(path):
    """Return [(name, ret, [params], platforms)] in file order."""
    if not path.is_file():
        die("ABI file not found: %s" % path)
    funcs = []
    section = None
    for raw in path.read_text(encoding="utf-8", errors="strict").splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1].strip()
            continue
        if section != "functions":
            continue
        # [functions]  name | ret | params | platforms | owner | doc
        parts = [p.strip() for p in line.split("|")]
        if len(parts) < 4:
            die("bad ABI line %r" % raw)
        name, ret = parts[0], parts[1]
        params = parts[2]
        platforms = parts[3]
        if ret not in ("i64", "void"):
            die("bad return type %r in %r" % (ret, raw))
        if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name):
            die("bad symbol name %r" % name)
        plist = []
        if params and params != "-":
            for spec in params.split(","):
                spec = spec.strip()
                m = re.fullmatch(r"([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([a-z0-9]+)", spec)
                if not m:
                    die("bad parameter %r in %r" % (spec, raw))
                pname, ptype = m.group(1), m.group(2)
                if ptype not in EXPANSIONS:
                    die("unknown parameter type %r in %r" % (ptype, raw))
                plist.append(EXPANSIONS[ptype][0].format(n=pname))
                plist.extend(x.format(n=pname) for x in EXPANSIONS[ptype][1:])
        funcs.append((name, ret, plist, platforms))
    if not funcs:
        die("no symbols parsed from %s" % path)
    return funcs


def canon(param):
    """Canonical form of one C parameter declaration: 'const uint8_t*path'."""
    p = re.sub(r"\s+", " ", param.strip())
    p = re.sub(r"\s*\*\s*", "*", p)
    p = re.sub(r"\s*\[\s*\]", "[]", p)
    return p


def parse_source(path):
    """Return {name: (ret, [canon params])} for non-static qlh_* definitions."""
    if not path.is_file():
        die("source file not found: %s" % path)
    text = path.read_text(encoding="utf-8", errors="strict")
    defs = {}
    # Definitions start in column 0; internal helpers are 'static' and 'qlh__*'.
    pat = re.compile(
        r"^(int64_t|void)[ \t]+(qlh_[A-Za-z0-9_]+)[ \t]*\(([^()]*)\)[ \t\r\n]*\{",
        re.MULTILINE,
    )
    for m in pat.finditer(text):
        ret, name, params = m.group(1), m.group(2), m.group(3)
        if name.startswith("qlh__"):
            continue
        plist = []
        if params.strip() and params.strip() != "void":
            for p in params.split(","):
                p = p.strip()
                if not p:
                    continue
                plist.append(canon(p))
        if name in defs:
            die("duplicate definition of %s in %s" % (name, path))
        defs[name] = (ret, plist)
    return defs


def main(argv):
    abi_path, src_path, verbose = ABI, SOURCE, False
    i = 1
    while i < len(argv):
        if argv[i] == "--abi" and i + 1 < len(argv):
            abi_path = Path(argv[i + 1]); i += 2
        elif argv[i] == "--source" and i + 1 < len(argv):
            src_path = Path(argv[i + 1]); i += 2
        elif argv[i] in ("-v", "--verbose"):
            verbose = True; i += 1
        elif argv[i] in ("-h", "--help"):
            print(__doc__); return 0
        else:
            die("unknown argument %r" % argv[i])

    funcs = parse_abi(abi_path)
    defs = parse_source(src_path)
    errors = []

    expected = {}
    for name, ret, plist, _platforms in funcs:
        expected[name] = ("void" if ret == "void" else "int64_t",
                          [canon(p) for p in plist])

    for name, (ret, plist) in expected.items():
        if name not in defs:
            errors.append("missing definition: %s" % name)
            continue
        got_ret, got_plist = defs[name]
        if got_ret != ret:
            errors.append("%s: return type %r, ABI says %r" % (name, got_ret, ret))
        if got_plist != plist:
            errors.append("%s: parameters (%s), ABI says (%s)"
                          % (name, ", ".join(got_plist), ", ".join(plist)))
        elif verbose:
            print("ok  %s%s(%s)" % (ret + " ", name, ", ".join(plist)))

    for name in defs:
        if name not in expected:
            errors.append("extra definition not in ABI: %s" % name)

    # The self-check table in ql_host.c must agree with the spec size.
    n = len(expected)
    src = src_path.read_text(encoding="utf-8", errors="strict")
    m = re.search(r"#define\s+QLH_ABI_SYMBOL_COUNT\s+(\d+)", src)
    if not m:
        errors.append("missing #define QLH_ABI_SYMBOL_COUNT")
    elif int(m.group(1)) != n:
        errors.append("QLH_ABI_SYMBOL_COUNT=%s, ABI has %d symbols"
                      % (m.group(1), n))
    if not re.search(r"qlh_abi_symbols\s*\[\s*QLH_ABI_SYMBOL_COUNT\s*\]", src):
        errors.append("missing qlh_abi_symbols[QLH_ABI_SYMBOL_COUNT] table")

    if errors:
        print("check_abi: FAIL (%d problem(s))" % len(errors), file=sys.stderr)
        for e in errors:
            print("  - " + e, file=sys.stderr)
        return 1
    print("check_abi: OK - %d/%d ABI symbols defined with exact signatures"
          % (n, n))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
