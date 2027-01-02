"""Compile sibling modules against a workspace crate and verify primary spans."""

import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def dependencies(package, names):
    output = subprocess.check_output(
        ["cargo", "build", "--locked", "-p", package, "--message-format=json"],
        cwd=ROOT, encoding="utf8",
    )
    flags = []
    search = set()
    for line in output.splitlines():
        artifact = json.loads(line)
        name = artifact.get("target", {}).get("name")
        for path in artifact.get("filenames", []):
            if path.endswith((".rlib", ".dll", ".so", ".dylib")):
                search.add(Path(path).parent)
            if name in names and path.endswith(".rlib"):
                flags.extend(["--extern", f"{name}={path}"])
    for directory in sorted(search):
        flags.extend(["-L", f"dependency={directory}"])
    return flags


def check(package, source, names, cases):
    flags = dependencies(package, names)
    base = (source / "lib.rs").read_text(encoding="utf8").rstrip() + "\n"
    added = base.count("\n") + 1
    for label, expected, mutation in cases:
        # rustc reads the crate root from stdin and resolves its modules in source.
        result = subprocess.run(
            ["rustc", "--edition=2024", "--crate-type=lib", "--emit=metadata",
             "--error-format=json", *flags, "-o", "-", "-"],
            input=(base + mutation + "\n").encode(), cwd=source,
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
        )
        diagnostics = result.stderr.decode("utf8")
        errors = [json.loads(line) for line in diagnostics.splitlines()]
        codes = [
            error["code"]["code"] for error in errors
            if error["level"] == "error" and error.get("code")
            and any(span["is_primary"] and span["file_name"] == "<anon>"
                    and span["line_start"] == added for span in error["spans"])
        ]
        if expected is None:
            if result.returncode:
                raise SystemExit(diagnostics)
        elif not result.returncode or codes != [expected]:
            raise SystemExit(f"{label}: expected {expected} at line {added}, got {diagnostics}")
        print(label, expected or "compiled")
