"""Compare installed PE imports against the Rust proxy export map (pefile)."""
import argparse
import csv
import os
import re
import tomllib
from collections import Counter
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--games-root", type=Path, default=os.getenv("MODERN_AOI_GAMES_ROOT") or Path.cwd())
parser.add_argument("directories", nargs="*", type=Path)
args = parser.parse_args()
games = args.directories or [Path(p.strip()) for p in os.getenv("MODERN_AOI_COMPAT_GAMES", "").split(";") if p.strip()]
if not games:
    parser.error("pass game directories or set MODERN_AOI_COMPAT_GAMES (semicolon-separated)")
games_root = args.games_root
for game in games:
    if not (games_root / game).is_dir():
        parser.error(f"missing directory: {games_root / game}")

import pefile

root = Path(__file__).resolve().parents[1]
out = root / "target/compat-audit"
out.mkdir(parents=True, exist_ok=True)
names = (root / "proxy/exports.txt").read_text(encoding="utf-8").splitlines()
wrapped = {int(n) for n in re.findall(r'(\d+) => "_', (root / "proxy/build.rs").read_text(encoding="utf-8"))}
profiles = {}
for path in (root / "profiles").glob("*.toml"):
    profile = tomllib.loads(path.read_text(encoding="utf-8"))
    if layout := profile.get("adm"):
        fields = layout["ags"]
        engine = layout["engine"]
        profiles[engine["timestamp"], engine["image_size"]] = {
            fields["font"]: "CreateFontA", fields["client"]: "ScreenToClient",
            fields["text"]: "DrawTextExA" if profile["engine"] == "adm40" else "ExtTextOutA",
        }


def imports(folder, file):
    pe = pefile.PE(str(file))
    slots = profiles.get((pe.FILE_HEADER.TimeDateStamp, pe.OPTIONAL_HEADER.SizeOfImage), {})
    for group in getattr(pe, "DIRECTORY_ENTRY_IMPORT", []):
        dll = group.dll.decode().lower()
        if not (dll.startswith("adm") or dll in ("ipf33.dll", "user32.dll", "gdi32.dll")):
            continue
        exports = {}
        if (folder / dll).exists():
            exports = {e.ordinal: (e.name or b"").decode() for e in
                       pefile.PE(str(folder / dll)).DIRECTORY_ENTRY_EXPORT.symbols}
        for imp in group.imports:
            rva = imp.address - pe.OPTIONAL_HEADER.ImageBase
            name = imp.name.decode() if imp.name else exports.get(imp.ordinal, "?")
            ordinal = imp.ordinal or next((k for k, v in exports.items() if v == name), "")
            status = "native"
            if dll.startswith("adm"):
                exports_for_dll = names + (["_ADM_DisplayScreen3@36"] if dll == "adm40.dll" else [])
                if dll not in ("adm41.dll", "adm40.dll") or not ordinal or ordinal > len(exports_for_dll) or exports_for_dll[ordinal-1] != name:
                    status = "ABI review"
                elif ordinal in wrapped or ordinal == 68:
                    status = "wrapper"
                else:
                    status = "forwarded"
            elif file.name.lower() == "ags.dll" and slots.get(rva) == name:
                status = "IAT candidate"
            elif re.search("Text|Font|Blt|Mouse|Cursor|ScreenToClient|DIB|Paint|WindowPos", name):
                status = "review drawing/input"
            yield folder.name, file.name, dll, ordinal, name, hex(rva), status


with (out / "audit.tsv").open("w", newline="", encoding="utf-8") as f:
    writer = csv.writer(f, delimiter="\t")
    writer.writerow(["game", "module", "dll", "ordinal", "symbol", "iat_rva", "coverage"])
    for game in games:
        folder = games_root / game
        counts = Counter()
        for file in sorted(folder.iterdir()):
            if file.suffix.lower() not in (".bin", ".exe") and file.name.lower() not in (
                    "ags.dll", "agm.dll", "aoilib.dll"):
                continue
            rows = list(imports(folder, file))
            writer.writerows(rows)
            counts.update(row[-1] for row in rows)
            print(game, file.name, len(rows))
        print(game, dict(counts))
