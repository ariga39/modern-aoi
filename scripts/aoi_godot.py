"""Build the Windows bridge and run the GL contract test (Python 3.11+, Pillow)."""

import argparse
import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import wave

ROOT = Path(__file__).resolve().parents[1]
FRONT = ROOT / "frontend"
OUT = ROOT / "target/tmp/mold2-test"
EXE = "Godot_v4.7.2-stable_win64.exe"


def godot():
    binary = os.getenv("GODOT_BIN") or shutil.which(EXE) or shutil.which("godot")
    if not binary and (appdata := os.getenv("LOCALAPPDATA")):
        local = Path(appdata) / "modern-aoi/godot" / EXE
        if local.is_file():
            binary = local
    if not binary or not subprocess.check_output(
        [binary, "--audio-driver", "Dummy", "--version"]
    ).startswith(b"4.7.2."):
        raise SystemExit("Set GODOT_BIN to Godot 4.7.2")
    return binary


def fixtures(root):
    from PIL import Image, ImageDraw, ImageFont

    for sub in ["art", "hd/art", "voice", "se", "chime", "streamer/art"]:
        (root / sub).mkdir(parents=True)
    header = struct.pack("<8s7I", b"AOIMOV01", 2, 2, 10, 1, 2, 16000, 3200)
    frames = bytes([255, 0, 0, 255]) * 4 + bytes([0, 255, 0, 255]) * 4
    pcm = struct.pack("<ff", 0.01, -0.01) * 3200
    for name in ("a", "b"):
        (root / name).write_bytes(header + frames + pcm)
    font = ImageFont.truetype("arial.ttf", 19)
    small = ImageFont.truetype("arial.ttf", 14)
    ink = "#e2f6ff"
    mint = "#75efd5"

    def asset(key, image, scale=0):
        w, h = image.size
        pixels = image.tobytes("raw", "BGRA")
        header = bytearray(120)
        struct.pack_into("<4sIII", header, 0, b"AGF\0", 1, 120 + len(pixels), 116)
        struct.pack_into("<5I", header, 24, 92, w, h, w, h)
        struct.pack_into("<I", header, 116, (w * h << 8) | 1)
        (root / f"art/{key}.agf").write_bytes(header + pixels)
        if scale:
            image.resize((w * scale, h * scale), Image.Resampling.NEAREST).save(
                root / f"hd/art/{key}.agf.png"
            )

    bg = Image.new("RGBA", (1280, 720), "#101829")
    draw = ImageDraw.Draw(bg)
    for x in range(72, 1220, 8):
        draw.point((x, 110), fill="#538497")
    for x, title in [(72, "01     /     SELECT A PAIR"), (544, "02     /     ACTIONS"),
                     (1020, "03     /     RECORDS")]:
        draw.text((x, 130), title, fill=mint, font=small)
    draw.text((72, 478), "OUTPUT LEVEL", fill=ink, font=small)
    draw.text((1020, 62), "SYSTEM   ONLINE", fill=mint, font=small)
    asset("background", bg)
    hd = root / "modern-aoi/hd"
    hd.mkdir(parents=True)
    bg.resize((2560, 1440)).save(hd / "panel.png")
    (hd / "manifest.tsv").write_text(
        "archive\tentry\tfile\nart\tbackground.agf\tpanel.png\n", encoding="utf8")
    translations = root / "modern-aoi/translations"
    translations.mkdir()
    (translations / "sample.tsv").write_text(
        "context\tsource\ttarget\nsignal#4\tSignal acquired\tConnected\n", encoding="utf8")
    (root / "broken.tsv").write_text("invalid", encoding="utf8")
    for key, label, scale, accent in [
        ("card1", "Alpha", 1, mint), ("card2", "Reorder", 2, "#ecb57d"),
        ("card4", "Next page", 4, "#acafff"), ("edit", "Edit note", 0, ink),
        ("listen", "Play voice", 0, mint), ("confirm", "Confirm", 0, mint),
        ("cancel", "Cancel", 0, ink),
    ]:
        w, h = (204, 270) if scale else (188, 58)
        image = Image.new("RGBA", (w, h * 3))
        draw = ImageDraw.Draw(image)
        for i, fill in enumerate(["#1c2c43", "#254460", "#385974"]):
            y = i * h
            draw.rounded_rectangle((0, y, w-1, y+h-1), 18, fill, outline=accent, width=2)
            if scale:
                draw.text((20, y+18), f"ORBIT    /    0{scale}", font=small, fill=accent)
                for j in range(3):
                    r = 30 + j * 14
                    draw.ellipse((102-r, y+125-r, 102+r, y+125+r), outline=accent)
                draw.ellipse((85, y+108, 119, y+142), fill=accent)
                draw.ellipse((139, y+82, 153, y+96), fill=accent)
            draw.text((w//2, y+h-30), label, anchor="mm", font=font, fill=ink)
        asset(key, image, scale)
    replay = Image.new("RGBA", (64, 64))
    draw = ImageDraw.Draw(replay)
    for index, color in enumerate([mint, ink, "#ecb57d", "#596877"]):
        x, y = 32 * (index % 2), 32 * (index // 2)
        draw.ellipse((x+1, y+1, x+30, y+30), fill=color)
        draw.polygon([(x+12, y+9), (x+12, y+23), (x+23, y+16)], fill="#101829")
    asset("replay", replay, 2)
    for key, color in [("thumb_a", mint), ("thumb_b", "#ecb57d")]:
        asset(key, Image.new("RGBA", (54, 54), color), 2)
    Image.new("RGBA", (54, 54), "#596877").save(root / "streamer/art/thumb_b.agf.png")
    for key, color in [("idle", mint), ("pulse", ink), ("glow", "#ecb57d")]:
        asset(key, Image.new("RGBA", (16, 16), color))
    for key in ["panel", "top", "side", "base", "corner"]:
        asset(key, Image.new("RGBA", (16, 16), "#234457" if key == "panel" else mint))
    asset("track", Image.new("RGBA", (422, 32), "#254460"))
    asset("thumb", Image.new("RGBA", (24, 32), mint))
    digits = Image.new("RGBA", (220, 36))
    draw = ImageDraw.Draw(digits)
    for i in range(10):
        draw.text((22*i+11, 18), str(i), anchor="mm", font=font, fill=ink)
    asset("digits", digits)
    with wave.open(str(root / "voice/tone.wav"), "wb") as wav:
        wav.setparams((1, 2, 16000, 0, "NONE", ""))
        wav.writeframes(b"".join(struct.pack("<h", int(300 * math.sin(i / 9)))
                                 for i in range(80000)))
    shutil.copy(root / "voice/tone.wav", root / "se/tone.wav")
    with wave.open(str(root / "chime/tone.wav"), "wb") as wav:
        wav.setparams((1, 2, 16000, 0, "NONE", ""))
        wav.writeframes(b"".join(struct.pack("<h", int(300 * math.sin(i / 6)))
                                 for i in range(32000)))


def run_engine(binary, *args):
    proc = subprocess.run([binary, "--audio-driver", "Dummy", "--path", FRONT, *args], stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, timeout=100)
    log = proc.stdout.decode("utf8", "replace")
    print(log.encode("ascii", "backslashreplace").decode(), flush=True)
    if proc.returncode or any(s in log for s in ("ERROR:", "leaked at exit", "RIDs leaked", "Parse Error")):
        raise SystemExit("Godot failed")
    return log


def import_project(binary):
    # Load the extension at startup to avoid a first-import exit crash.
    extensions = FRONT / ".godot/extension_list.cfg"
    imported = extensions.parent / "imported"
    marker = imported / f".aoi-{EXE}.stamp"
    if marker.is_file() and extensions.is_file():
        return
    if not extensions.exists():
        extensions.parent.mkdir(exist_ok=True)
        extensions.write_text("res://aoi.gdextension\n", encoding="utf8")
    run_engine(binary, "--headless", "--import")
    marker.touch()


def test_orbit(binary, root):
    def run(stage, marker):
        log = run_engine(binary, "--rendering-method", "gl_compatibility",
                         "--fixed-fps", "60", "--script",
                         "res://tests/test_orbit_shell.gd", "--", root, stage)
        if marker not in log or "OpenGL" not in log:
            raise SystemExit(f"Orbit shell failed during {stage}")

    profiles = root / "profiles"
    studio = profiles / "synthetic/slot_00.json"
    original = studio.read_bytes()
    run("save", "ORBIT SHELL SAVED")
    slot = profiles / "orbit/slot_00.json"
    bank = profiles / "orbit/global.json"
    before = (slot.read_bytes(), bank.read_bytes())
    # On Windows the open handle prevents replacement of the last file in the batch.
    with slot.open("rb"):
        run("reload", "ORBIT SHELL PASS")
    (root / "a").unlink()
    (root / "b").write_bytes(b"AOIMOV01")
    run("broken", "ORBIT MEDIA ERRORS PASS")
    if before != (slot.read_bytes(), bank.read_bytes()) or original != studio.read_bytes():
        raise SystemExit("Cross-title save or failed transaction changed a checkpoint")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--no-default-features", action="store_true")
    builds = parser.add_mutually_exclusive_group()
    builds.add_argument("--release", action="store_true")
    builds.add_argument("--debug", action="store_true", help="Use a debug build for --play")
    parser.add_argument("--test", action="store_true")
    parser.add_argument("--play", action="store_true", help="Launch playable Kaitou window")
    parser.add_argument("--game-dir", default="", help="Read-only game directory for --play")
    parser.add_argument("--profile-dir", default="", help="Save profile directory for --play")
    parser.add_argument("--tsv", default="", help="Optional translation TSV for --play")
    parser.add_argument("--hd", default="", help="Optional 2x HD pack directory for --play")
    parser.add_argument("--streamer", action="store_true", help="Start in Streamer Mode")
    args = parser.parse_args()
    os.chdir(ROOT)
    flags = ["--locked", "-p", "aoi-gdext"]
    if args.no_default_features:
        flags.append("--no-default-features")
        tree = subprocess.check_output(["cargo", "tree", *flags, "-f", "{p} {f}"], encoding="utf8")
        # Cargo includes the checkout directory in local package names.
        packages = tree.replace(str(ROOT), "").lower()
        if "aoi-title-" in packages or "kaitou" in packages or "maken" in packages:
            raise SystemExit("Title feature leaked into synthetic build")
    if args.test and (args.release or not args.no_default_features):
        parser.error("--test requires a debug --no-default-features build")
    if args.play and args.no_default_features:
        parser.error("--play requires default title features")
    if args.play and not args.game_dir:
        parser.error("--play requires --game-dir")
    release = args.release or (args.play and not args.debug)
    mode = "release" if release else "debug"
    subprocess.run(["cargo", "build", *flags, *(["--release"] if release else [])], check=True)
    dest = FRONT / "bin/windows/x86_64" / mode
    dest.mkdir(parents=True, exist_ok=True)
    shutil.copy(ROOT / "target" / mode / "aoi_gdext.dll", dest)
    if args.release and not args.play:
        return
    binary = godot()
    if args.play:
        prof = args.profile_dir or str(ROOT / "run/profile-kaitou")
        Path(prof).mkdir(parents=True, exist_ok=True)
        cmd = [
            binary,
            "--path",
            str(FRONT),
            "--rendering-method",
            "gl_compatibility",
            "res://titles/kaitou/main.tscn",
            "--",
            str(Path(args.game_dir).resolve()),
            str(Path(prof).resolve()),
            str(Path(args.tsv).resolve()) if args.tsv else "",
            str(Path(args.hd).resolve()) if args.hd else "",
            "1" if args.streamer else "0",
        ]
        # The editor selects windows.debug even when running a project directly.
        debug = dest.parent / "debug/aoi_gdext.dll"
        backup = debug.with_suffix(".dll.backup")
        if release:
            debug.parent.mkdir(parents=True, exist_ok=True)
            if backup.exists():
                raise SystemExit("Restore the previous debug DLL backup before launching")
            if debug.exists():
                debug.rename(backup)
        try:
            if release:
                shutil.copy(dest / debug.name, debug)
            import_project(binary)
            subprocess.run(cmd, check=True)
        finally:
            if release:
                if backup.exists():
                    backup.replace(debug)
                else:
                    debug.unlink(missing_ok=True)
        return
    import_project(binary)
    if args.test:
        OUT.mkdir(exist_ok=True, parents=True)
        with tempfile.TemporaryDirectory() as tmp:
            fixtures(Path(tmp))
            log = run_engine(binary, "--rendering-method", "gl_compatibility", "--script",
                             "res://tests/test_shell_input.gd", "--", tmp, Path(tmp) / "input")
            if "SHELL INPUT PASS" not in log:
                raise SystemExit("Shell input failed")
            phases = [("save", "MOLD2 SAVED"), ("reload", "MOLD2 PASS"), ("invalid", "MOLD2 REJECTED")]
            for phase, marker in phases:
                if phase == "invalid":
                    test_orbit(binary, Path(tmp))
                    slot = Path(tmp) / "profiles/synthetic/slot_00.json"
                    save = json.loads(slot.read_text(encoding="utf8"))
                    save["progress"]["title_state"]["volume"] = 101
                    slot.write_text(json.dumps(save), encoding="utf8")
                log = run_engine(binary, "--rendering-method", "gl_compatibility", "--script",
                                 "res://tests/test_mold2_common.gd", "--", tmp, OUT, phase)
                if marker not in log or "OpenGL" not in log:
                    raise SystemExit(f"GL test failed during {phase}")


if __name__ == "__main__":
    main()
