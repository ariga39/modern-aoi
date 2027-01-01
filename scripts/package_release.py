"""Package the Windows x86_64 standalone runtime with Python 3.11+."""

import argparse
import filecmp
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
FRONT = ROOT / "frontend"
VERSION = tomllib.loads((ROOT / "aoi-gdext/Cargo.toml").read_text("utf8"))["package"]["version"]
EXE, DLL, CONFIG = FILES = ("modern-aoi.exe", "aoi_gdext.dll", "modern-aoi.toml")
DEFAULT = ROOT / "aoi-core" / CONFIG


def archive(folder, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as package:
        for name in FILES:
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            entry.compress_type = zipfile.ZIP_DEFLATED
            with (folder / name).open("rb") as src, package.open(entry, "w") as dst:
                shutil.copyfileobj(src, dst)
    with zipfile.ZipFile(path) as package:
        if package.namelist() != list(FILES) or package.testzip():
            raise ValueError("Invalid release archive")


def self_test():
    cfg = tomllib.loads(DEFAULT.read_text("utf8"))
    assert cfg == dict(schema_version=1, graphics="auto", streamer=False,
                       hd_path="modern-aoi/hd", save_dir="modern-aoi/saves")
    subprocess.run(["cargo", "test", "--locked", "--offline", "-p", "aoi-core", "--lib",
                    "portable_round_trip"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name in (*FILES, "extra.pck"):
            (root / name).write_text(name)
        archive(root, root / "first.zip")
        archive(root, root / "second.zip")
        assert (root / "first.zip").read_bytes() == (root / "second.zip").read_bytes()
    print("Release self-test passed")


def run_engine(*args):
    result = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            timeout=300, encoding="utf8", errors="replace")
    log = result.stdout
    if result.returncode or "ERROR:" in log or "Parse Error" in log:
        raise SystemExit(f"Godot failed ({result.returncode})\n{log}")
    return log


def verify_empty(folder):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name in FILES:
            shutil.copyfile(folder / name, root / name)
        for lang in ("en", "zh", "ja"):
            config = DEFAULT.read_text("utf8") + f'\nui_lang = "{lang}"\n'
            (root / CONFIG).write_text(config, encoding="utf8")
            log = run_engine(root / EXE, "--headless", "--quit-after", "5",
                             "--log-file", root / "boot.log")
            catalog = (FRONT / f"common/locale/{lang}.po").read_text("utf8")
            labels = [catalog.split(f'msgid "aoi.{key}"\nmsgstr "')[1].split('"')[0]
                      for key in ("boot_error", "boot_help", "quit")]
            if "Modern Aoi boot error: " + " / ".join(labels) not in log:
                raise SystemExit(f"Missing {lang} boot screen\n{log}")
            print(f"Verified {lang} boot screen")


def export(godot, dest):
    if not subprocess.check_output([godot, "--version"]).startswith(b"4.7.2.stable"):
        raise SystemExit("Godot 4.7.2 stable required")
    commit = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"],
                                     cwd=ROOT, text=True).strip()
    print(f"Packaging Modern Aoi {VERSION} ({commit})", flush=True)
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "aoi-gdext"],
                   cwd=ROOT, env=dict(os.environ, MODERN_AOI_GIT_COMMIT=commit), check=True)
    target = ROOT / os.getenv("CARGO_TARGET_DIR", "target")
    lib = Path("bin/windows/x86_64")
    release = FRONT / lib / "release" / DLL
    release.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(target / "release" / DLL, release)

    # The editor loads the debug library even for a release export.
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        project = root / "frontend"
        shutil.copytree(FRONT, project, ignore=shutil.ignore_patterns(".godot", "bin", "tests"))
        for mode in ("debug", "release"):
            folder = project / lib / mode
            folder.mkdir(parents=True)
            shutil.copyfile(release, folder / DLL)
        (project / ".godot").mkdir()
        (project / ".godot/extension_list.cfg").write_text("res://aoi.gdextension\n", encoding="utf8")
        output = root / "export"
        output.mkdir()
        engine = [godot, "--headless", "--path", project, "--log-file", root / "editor.log"]
        run_engine(*engine, "--import")
        run_engine(*engine, "--export-release", "Windows Desktop", output / EXE)
        if not filecmp.cmp(output / DLL, release, shallow=False):
            raise SystemExit("Godot exported a different library")
        shutil.copyfile(output / EXE, dest / EXE)
        shutil.copyfile(output / DLL, dest / DLL)
        shutil.copyfile(DEFAULT, dest / CONFIG)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--godot-bin", default=os.getenv("GODOT_BIN"))
    parser.add_argument("--out", type=Path, default=Path("dist/modern-aoi"))
    parser.add_argument("--zip", type=Path, nargs="?",
                        const=Path(f"dist/modern-aoi-v{VERSION}-windows-x86_64.zip"))
    parser.add_argument("--verify-empty", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    if not args.godot_bin:
        parser.error("Set GODOT_BIN or pass --godot-bin")
    dest = args.out.resolve()
    if args.zip and args.zip.resolve().is_relative_to(dest):
        parser.error("Place the zip outside the release directory")
    dest.mkdir(parents=True, exist_ok=True)
    if any(p.name not in FILES or not p.is_file() or p.is_symlink() for p in dest.iterdir()):
        parser.error("Use a dedicated release directory")
    export(args.godot_bin, dest)
    if args.verify_empty:
        verify_empty(dest)
    if args.zip:
        archive(dest, args.zip)


if __name__ == "__main__":
    main()
