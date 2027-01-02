"""Check engine and title isolation with Python 3.11+."""

import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
REGISTRY = Path("aoi-gdext/src/registry.rs")
DOMAIN = "aoi-maken-domain"
TREES = {
    DOMAIN: ["--edges", "normal", "--target", "all", "--all-features"],
    "aoi-runtime-crux": [],
    "aoi-core": [],
    "aoi-cli": ["--no-default-features"],
    "aoi-gdext": ["--no-default-features"]
}
SOURCES = {
    "runtime-crux/src": ".rs",
    "aoi-core/src": ".rs",
    "aoi-cli/src": ".rs",
    "aoi-gdext/src": ".rs",
    "frontend/common": ".gd"
}
TOKENS = (
    "kaitou ofc_ act_ tit_ msg_ sav_ opt_ exm_ landm prepara "
    "bupos rmap chipa chipb ng_plus act_fast raid_floor raid:move vigilance"
).split()
LEAK = re.compile(r"aoi_title_|(?<![a-z0-9])(?:" + "|".join(TOKENS) + ")", re.I)
# Allow only the feature, matching title ID and config lookup, never the whole file.
REGISTRATION = re.compile(
    r'^[ \t]*#\[cfg\(feature = "(?P<name>[a-z0-9_]+)"\)\]\s*'
    r'\("(?P=name)", Title::Game\(&aoi_title_(?P=name)::CONFIG\)\),',
    re.M,
)


def check_tree(package, output):
    if not output.startswith(package + " v"):
        raise ValueError(f"{package}: missing or unexpected cargo tree root")
    if package == DOMAIN and len(output.splitlines()) != 1:
        raise ValueError(f"{package}: normal dependencies are forbidden\n{output}")
    for line in output.splitlines():
        if "aoi-title-" in line:
            raise ValueError(f"{package}: title dependency in {line.strip()}")


def check_manifest(source, title=True):
    package = tomllib.loads(source).get("package", {})
    if not isinstance(package, dict):
        raise ValueError("invalid package")
    name = package.get("name")
    if not isinstance(name, str) or not name or (title and not name.startswith("aoi-title-")):
        raise ValueError("expected an aoi-title- package name")
    if package.get("publish") is not False:
        raise ValueError("expected publish = false")
    license_field = package.get("license")
    if not isinstance(license_field, dict) or license_field.get("workspace") is not True:
        raise ValueError("expected license.workspace = true")


def check_source(path, source):
    if path == REGISTRY:
        source = REGISTRATION.sub(lambda m: "\n" * m[0].count("\n"), source)
    for number, line in enumerate(source.splitlines(), 1):
        if path.suffix == ".gd" and "res://titles/" in line.lower():
            raise ValueError(f"{path}:{number}: title resource in common code")
        if match := LEAK.search(line):
            raise ValueError(f"{path}:{number}: title reference {match[0]!r}")


def check_title(manifest, title=True):
    try:
        check_manifest(manifest.read_text(encoding="utf8"), title)
    except (OSError, ValueError) as error:
        raise ValueError(f"{manifest.relative_to(ROOT)}: {error}") from error


def raise_error(error):
    raise error


def check():
    for package, flags in TREES.items():
        output = subprocess.check_output(
            ["cargo", "tree", "--locked", "-p", package, *flags, "-f", "{p}"],
            cwd=ROOT, encoding="utf8",
        )
        check_tree(package, output)

    titles = [p for p in (ROOT / "titles").iterdir() if p.is_dir()]
    if not titles:
        raise ValueError("no title directories found")
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf8"))["workspace"]
    for member in workspace["members"]:
        check_title(ROOT / member / "Cargo.toml", title=member.startswith("titles/"))

    for title in titles:
        if title.relative_to(ROOT).as_posix() not in workspace["members"]:
            check_title(title / "Cargo.toml")

    for directory, suffix in SOURCES.items():
        count = 0
        for base, dirs, files in os.walk(ROOT / directory, onerror=raise_error):
            for name in dirs:
                if (Path(base) / name).is_symlink():
                    raise ValueError(f"cannot scan linked directory {base}/{name}")
            for name in files:
                if name.endswith(suffix):
                    path = Path(base) / name
                    check_source(path.relative_to(ROOT), path.read_text(encoding="utf8"))
                    count += 1
        if not count:
            raise ValueError(f"{directory}: no {suffix} files scanned")


def self_test():
    from unittest.mock import patch

    def reject(fn, *args):
        try:
            fn(*args)
        except ValueError:
            return
        raise AssertionError(f"{fn.__name__} accepted {args!r}")

    for package in TREES:
        root = f"{package} v0.1.0\n"
        check_tree(package, root)
        reject(check_tree, package, "")
        reject(check_tree, package, root + "├── helper v1.0.0\n│   └── aoi-title-sample v0.1.0")
        reject(check_tree, package, root + "└── aoi-title-sample v0.1.0")

    root = f"{DOMAIN} v0.1.0\n"
    reject(check_tree, DOMAIN, root + "└── aoi-assets v0.1.0")
    reject(check_tree, DOMAIN, root + "├── helper v1.0.0\n│   └── aoi-core v0.1.0")

    valid = '[package]\nname = "aoi-title-sample"\npublish = false\nlicense.workspace = true'
    check_manifest(valid)
    common = valid.replace("aoi-title-", "")
    check_manifest(common, False)
    reject(check_manifest, common.replace("false", "true"), False)
    reject(check_manifest, common.replace("true", "false"), False)
    for field, invalid in [("aoi-title-", ""), ("false", "true"), ("true", "false")]:
        reject(check_manifest, valid.replace(field, invalid))
    for field in valid.splitlines()[1:]:
        reject(check_manifest, valid.replace(field, ""))
    reject(check_manifest, "")
    reject(check_manifest, "[package")
    with patch.object(Path, "read_text", side_effect=FileNotFoundError("missing manifest")):
        reject(check_title, ROOT / "titles/sample/Cargo.toml")

    arm = '#[cfg(feature = "kaitou")]\n("kaitou", Title::Game(&aoi_title_kaitou::CONFIG)),'
    check_source(REGISTRY, arm)
    reject(check_source, REGISTRY, arm + "\naoi_title_other::CONFIG")
    reject(check_source, REGISTRY, arm.replace('feature = "kaitou"', 'feature = "other"'))
    reject(check_source, REGISTRY, arm.split("\n", 1)[1])
    reject(check_source, Path("frontend/common/example.gd"), '"res://titles/sample"')
    for directory, suffix in SOURCES.items():
        path = Path(directory) / ("example" + suffix)
        check_source(path, "contact_info compact_view")
        reject(check_source, path, "aoi_title_sample::CONFIG")
        for token in TOKENS:
            reject(check_source, path, "test_" + token.upper() + "01")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    try:
        self_test() if args.self_test else check()
    except (OSError, ValueError, subprocess.CalledProcessError, AssertionError) as error:
        sys.exit(f"Architecture check failed: {error}")
    print("Architecture self-test passed" if args.self_test else "Architecture check passed")
