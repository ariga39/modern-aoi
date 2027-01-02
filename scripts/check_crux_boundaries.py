"""Compile independent mutations at the runtime shell boundary."""

import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "runtime-crux/src"
CASES = [
    ("control", None, "fn probe(s: &Session, r: &mut Request<Movie>) { let _ = s.core.resolve(r, Playback::Cancel); }"),
    ("removed dispatcher", "E0432", "use aoi_core::session::GameSession;"),
    ("private progress", "E0616", "fn probe(m: &mut Model) { m.progress = Progress::default(); }"),
    ("save completion", "E0603", 'fn probe() { let _ = app::Saved(Err("fake".into())); }'),
    ("playback completion", "E0603", "fn probe() { let _ = app::Played(1, Playback::Cancel); }"),
    ("commit receipt", "E0451", "fn probe(profile: Profile) { let _ = app::Committed { profile, merged: false }; }"),
    ("wrong reply", "E0308", "fn probe(s: &Session, r: &mut Request<Movie>) { let _ = s.core.resolve(r, true); }"),
    ("missing handler", "E0004", "fn probe(e: Effect) { match e { Effect::Present(_) | Effect::Movie(_) => () } }"),
]


def dependencies():
    output = subprocess.check_output(
        ["cargo", "build", "--locked", "-p", "aoi-runtime-crux", "--message-format=json"],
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
            if name in {"aoi_core", "crux_core", "tempfile"} and path.endswith(".rlib"):
                flags.extend(["--extern", f"{name}={path}"])
    for directory in sorted(search):
        flags.extend(["-L", f"dependency={directory}"])
    return flags


def main():
    flags = dependencies()
    base = (SOURCE / "lib.rs").read_text(encoding="utf8").rstrip() + "\n"
    added = base.count("\n") + 1
    for label, expected, mutation in CASES:
        # rustc reads the shell from stdin and resolves its modules in SOURCE.
        result = subprocess.run(
            ["rustc", "--edition=2024", "--crate-type=lib", "--emit=metadata",
             "--error-format=json", *flags, "-o", "-", "-"],
            input=(base + mutation + "\n").encode(), cwd=SOURCE,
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


if __name__ == "__main__":
    main()
