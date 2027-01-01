#!/usr/bin/env python3
"""Headless controller for ACV titles.

Snapshots report script only for visible text with a recognized dialogue tag.
last_script retains the engine context even on menus. Compact output omits it.
Stable waits compare visible elements on every presentation. Use --text-only
to ignore animated images and --no-after-change if input has already settled.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import tomllib
import ipaddress
import json
import os
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import time
from contextlib import ExitStack, contextmanager
from pathlib import Path

DEFAULT_SESSION = Path(tempfile.gettempdir()) / "modern-aoi-harness.json"

VK_MAP = {
    "lbutton": 0x01,
    "rbutton": 0x02,
    "back": 0x08,
    "backspace": 0x08,
    "tab": 0x09,
    "enter": 0x0D,
    "return": 0x0D,
    "shift": 0x10,
    "ctrl": 0x11,
    "control": 0x11,
    "alt": 0x12,
    "esc": 0x1B,
    "escape": 0x1B,
    "space": 0x20,
    "pageup": 0x21,
    "pagedown": 0x22,
    "end": 0x23,
    "home": 0x24,
    "left": 0x25,
    "up": 0x26,
    "right": 0x27,
    "down": 0x28,
}
for _i in range(1, 13):
    VK_MAP[f"f{_i}"] = 0x6F + _i
for _c in "abcdefghijklmnopqrstuvwxyz":
    VK_MAP[_c] = ord(_c.upper())
for _d in "0123456789":
    VK_MAP[_d] = ord(_d)

ARCHIVE_ROLES = {
    "kao": "face",
    "std": "portrait",
    "ev": "event_cg",
    "sam": "event_thumb",
    "bg": "bg",
    "chipa": "ui",
    "chipb": "ui",
    "ui": "ui",
    "sys": "ui",
    "build": "sprite",
    "unit": "sprite",
}


def parse_vk(value: str) -> int:
    key = value.strip().lower()
    if key in VK_MAP:
        return VK_MAP[key]
    try:
        vk = int(key, 0)
    except ValueError as exc:
        raise SystemExit(f"Unknown key name or virtual key code: {value}") from exc
    if not (1 <= vk <= 255):
        raise SystemExit(f"Virtual key code out of range (1..255): {vk}")
    return vk


def resolve_addr(addr: str | None, session_path: Path) -> tuple[str, int]:
    if not addr:
        if not session_path.is_file():
            raise SystemExit(
                f"No --addr given and session file not found: {session_path}"
            )
        data = json.loads(session_path.read_text(encoding="utf-8"))
        addr = data.get("addr")
    if not addr or ":" not in addr:
        raise SystemExit(f"Invalid harness address: {addr!r}")
    host, port_s = addr.rsplit(":", 1)
    return host, int(port_s)


def send_cmd(host: str, port: int, payload: dict, timeout: float = 30.0) -> dict:
    line = json.dumps(payload, ensure_ascii=False, separators=(",", ":")) + "\n"
    with socket.create_connection((host, port), timeout=timeout) as sock:
        sock.settimeout(timeout)
        sock.sendall(line.encode("utf-8"))
        chunks: list[bytes] = []
        while True:
            buf = sock.recv(65536)
            if not buf:
                break
            chunks.append(buf)
            if b"\n" in buf:
                break
    raw = b"".join(chunks).split(b"\n", 1)[0].decode("utf-8", errors="replace").strip()
    if not raw:
        raise RuntimeError("Empty response from harness")
    return json.loads(raw)


def union_rect(a, b):
    x, y = min(a[0], b[0]), min(a[1], b[1])
    return [x, y, max(a[0] + a[2], b[0] + b[2]) - x, max(a[1] + a[3], b[1] + b[3]) - y]


def compact_elements(elements: list[dict]) -> list[dict]:
    """Coalesce touching fragments without changing the raw IPC snapshot."""
    groups = {}
    output = []
    for original in elements:
        item = original.copy()
        output.append(item)
        rect = item.get("rect")
        if not rect:
            continue
        if item.get("kind") == "text" and item.get("text"):
            key = ("text", item["text"], item.get("tag"))
            gap = min(32, rect[3])
        elif item.get("kind") == "image" and (item.get("asset") or item.get("crc")):
            key = (
                "image",
                item.get("asset") or item["crc"],
                item.get("desc"),
                item.get("role"),
            )
            gap = 1
        else:
            continue
        indices = groups.setdefault(key, [])
        # A late quad can bridge two earlier fragments.
        index = len(output) - 1
        for other_index in reversed(indices):
            other = output[other_index]
            box = other["rect"]
            if any(
                max(box[i], rect[i])
                > min(box[i] + box[i + 2], rect[i] + rect[i + 2]) + gap
                for i in (0, 1)
            ):
                continue
            rect = union_rect(box, rect)
            other["rect"] = rect
            if item.get("tile") and other.get("tile"):
                other["tile"] = union_rect(item["tile"], other["tile"])
            output[index] = None
            item, index = other, other_index
            indices.remove(other_index)
        indices.append(index)
    return [
        e
        for e in output
        if e is not None
        and not (
            e.get("kind") == "image"
            and not e.get("desc")
            and e.get("rect")
            and min(e["rect"][2:]) <= 8
        )
    ]


def format_compact(snap: dict, *, raw: bool = False) -> str:
    lines = [
        f"frame={snap.get('frame', 0)} size={snap.get('size')} script={snap.get('script')!r} cursor={snap.get('cursor')}"
    ]
    elements = snap.get("elements", [])
    for i, e in enumerate(elements if raw else compact_elements(elements)):
        r = e.get("rect", [0, 0, 0, 0])
        cx = r[0] + r[2] // 2
        cy = r[1] + r[3] // 2
        role = e.get("role", e.get("kind", "?"))
        color = e.get("color", "0xffffffff")
        dim = "" if color == "0xffffffff" else f" color={color}"
        if e.get("kind") == "text":
            tag = f" {e['tag']}" if e.get("tag") else ""
            body = e.get("text")
            if body is None and "text_len" in e:
                body = f"<len={e['text_len']}>"
            lines.append(
                f"  [{i:02d}] text{tag} @ ({r[0]},{r[1]},{r[2]}x{r[3]}) center=({cx},{cy}){dim}: {body!r}"
            )
        else:
            asset = e.get("asset") or e.get("crc") or "unknown"
            tile = f" tile={e['tile']}" if e.get("tile") else ""
            desc = f" desc={e['desc']!r}" if e.get("desc") else ""
            lines.append(
                f"  [{i:02d}] {role} @ ({r[0]},{r[1]},{r[2]}x{r[3]}) center=({cx},{cy}) {asset}{tile}{desc}{dim}"
            )
    popups = snap.get("popups") or []
    if popups:
        lines.append(f"  popups={len(popups)} last={popups[-1]}")
    diag = snap.get("diag") or {}
    if diag:
        lines.append("  diag: " + " ".join(f"{k}={v}" for k, v in diag.items()))
    return "\n".join(lines)


def classify_archive(archive: str) -> str:
    return ARCHIVE_ROLES.get(archive.strip().lower(), "image")


def catalog_init(manifest_path: Path, out_path: Path, merge: bool = True) -> dict:
    existing: dict[str, tuple[str, str]] = {}
    if merge and out_path.is_file():
        for line in out_path.read_text(encoding="utf-8").splitlines():
            if not line or line.startswith(("#", "key\t")):
                continue
            parts = line.split("\t")
            if len(parts) >= 2:
                existing[parts[0].lower()] = (
                    parts[1],
                    parts[2] if len(parts) > 2 else "",
                )

    rows: list[tuple[str, str, str]] = []
    seen: set[str] = set()
    counts: dict[str, int] = {}
    with manifest_path.open("r", encoding="utf-8") as fh:
        header = fh.readline().rstrip("\r\n").split("\t")
        idx_archive = header.index("archive")
        idx_path = header.index("path")
        for line in fh:
            parts = line.rstrip("\r\n").split("\t")
            if len(parts) <= max(idx_archive, idx_path):
                continue
            key = parts[idx_path].replace("\\", "/").lower()
            if key in seen:
                continue
            seen.add(key)
            if key in existing:
                role, desc = existing[key]
            else:
                role = classify_archive(parts[idx_archive])
                desc = ""
            counts[role] = counts.get(role, 0) + 1
            rows.append((key, role, desc))

    for key, (role, desc) in existing.items():
        if key not in seen:
            counts[role] = counts.get(role, 0) + 1
            rows.append((key, role, desc))

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("w", encoding="utf-8", newline="\n") as fh:
        fh.write("key\trole\tdesc\n")
        for key, role, desc in sorted(rows):
            fh.write(f"{key}\t{role}\t{desc}\n")
    return {"ok": True, "path": str(out_path), "total": len(rows), "roles": counts}


def profile_exe(repo_root: Path, profile_id: str) -> str | None:
    path = repo_root / "profiles" / f"{profile_id}.toml"
    if not path.is_file():
        return None
    for line in path.read_text(encoding="utf-8").splitlines():
        s = line.strip()
        if s.startswith("exe") and "=" in s:
            return s.split("=", 1)[1].strip().strip('"')
    return None


def find_exe(game_dir: Path, explicit: str | None, profile_id: str | None) -> Path:
    if explicit:
        p = game_dir / explicit
        if not p.is_file():
            raise SystemExit(f"Executable not found: {p}")
        return p
    if profile_id:
        name = profile_exe(Path(__file__).resolve().parent.parent, profile_id)
        if name and (game_dir / name).is_file():
            return game_dir / name
    skip = ("unins", "setup", "config", "install", "update", "dxsetup")
    cands = [
        p
        for p in game_dir.iterdir()
        if p.is_file()
        and p.suffix.lower() == ".exe"
        and not p.name.lower().startswith(skip)
    ]
    if not cands:
        raise SystemExit(f"No game executable found in {game_dir}")
    return max(cands, key=lambda p: p.stat().st_size)


VM_FIELDS = ("main_timestamp", "main_size_of_image", "dialogue_caller_rva",
             "log_caller_rva", "vm_ptr_rva", "buf_offset", "len_offset", "pc_offset")


def configure_vm(env: dict, profile: Path | None) -> None:
    env.pop("MODERN_AOI_SCRIPT_VM", None)
    if profile:
        vm = tomllib.loads(profile.read_text(encoding="utf-8")).get("script_vm")
        if vm is not None:
            fields = VM_FIELDS + (("active_vm_offset",) if "active_vm_offset" in vm else ())
            env["MODERN_AOI_SCRIPT_VM"] = ":".join(f"{vm[field]:x}" for field in fields)


def require_save_proxy(game_dir: Path, candidate: Path | None = None) -> None:
    proxy = game_dir / "acv_d3d92.dll"
    candidate = candidate or (Path(__file__).resolve().parents[1] /
                              "target/i686-pc-windows-msvc/release/acv_d3d92.dll")
    if (
        not proxy.is_file()
        or b"modern-aoi/acv/save-redirection/v1" not in proxy.read_bytes()
        or not candidate.is_file()
        or hashlib.sha256(proxy.read_bytes()).digest() != hashlib.sha256(candidate.read_bytes()).digest()
    ):
        raise SystemExit("Installed ACV proxy does not match the save redirection release build")


def save_files(source: Path):
    """Include standalone saves and every file under a save directory."""

    def visit(item: Path):
        if (
            item.is_symlink()
            or getattr(item.stat(follow_symlinks=False), "st_file_attributes", 0)
            & stat.FILE_ATTRIBUTE_REPARSE_POINT
        ):
            raise ValueError(f"Cannot isolate linked save: {item.name}")
        yield item
        if item.is_dir():
            for child in item.iterdir():
                yield from visit(child)

    for item in source.iterdir():
        if item.name.lower().endswith(".sav"):
            yield from visit(item)


def seed_saves(source: Path, dest: Path, fresh: bool) -> None:
    if dest.resolve().is_relative_to(source.resolve()):
        raise ValueError("Temporary saves must be outside the game directory")
    dest.mkdir()
    if not fresh:
        for item in save_files(source):
            target = dest / item.relative_to(source)
            if item.is_dir():
                target.mkdir()
            else:
                shutil.copyfile(item, target)


def settings_files(source: Path):
    for name in ("Ags4.ini", "Ags5.ini"):
        item = source / name
        if item.is_file():
            yield item


def kernel():
    from ctypes import wintypes as w

    api = ctypes.WinDLL("kernel32", use_last_error=True)
    for name, result, args in [
        ("CreateJobObjectW", w.HANDLE, [w.LPVOID, w.LPCWSTR]),
        ("OpenJobObjectW", w.HANDLE, [w.DWORD, w.BOOL, w.LPCWSTR]),
        ("AssignProcessToJobObject", w.BOOL, [w.HANDLE, w.HANDLE]),
        ("TerminateJobObject", w.BOOL, [w.HANDLE, w.UINT]),
        (
            "QueryInformationJobObject",
            w.BOOL,
            [w.HANDLE, w.DWORD, w.LPVOID, w.DWORD, w.LPVOID],
        ),
        ("ResumeThread", w.DWORD, [w.HANDLE]),
        ("CloseHandle", w.BOOL, [w.HANDLE]),
        (
            "CreateFileW",
            w.HANDLE,
            [w.LPCWSTR, w.DWORD, w.DWORD, w.LPVOID, w.DWORD, w.DWORD, w.HANDLE],
        ),
    ]:
        fn = getattr(api, name)
        fn.restype, fn.argtypes = result, args
    return api


def checked(value):
    if not value:
        raise ctypes.WinError(ctypes.get_last_error())
    return value


@contextmanager
def game_process(exe: Path, env: dict, visible: bool, job_name: str):
    # Keep the initial thread suspended until its descendants are covered too.
    import _winapi

    api = kernel()
    startup = subprocess.STARTUPINFO()
    if not visible:
        startup.dwFlags = subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
    with ExitStack() as stack:
        # Deny writes and renames to existing originals even before the first
        # proxy dispatch. The engine opens private copies after installation.
        # AGS otherwise persists the headless window position on exit.
        for item in [*save_files(exe.parent), *settings_files(exe.parent)]:
            if item.is_dir():
                continue
            handle = api.CreateFileW(str(item), 0x80000000, 1, None, 3, 0, None)
            if handle == ctypes.c_void_p(-1).value:
                raise ctypes.WinError(ctypes.get_last_error())
            stack.callback(api.CloseHandle, handle)
        job = checked(api.CreateJobObjectW(None, job_name))
        stack.callback(api.CloseHandle, job)
        process, thread, pid, _ = _winapi.CreateProcess(
            str(exe), None, None, None, False, 4, env, str(exe.parent), startup
        )
        stack.callback(api.CloseHandle, process)
        stack.callback(api.CloseHandle, thread)
        if not api.AssignProcessToJobObject(job, process):
            error = ctypes.WinError(ctypes.get_last_error())
            _winapi.TerminateProcess(process, 1)
            raise error

        def running():
            # JOBOBJECT_BASIC_ACCOUNTING_INFORMATION ends in four DWORD counts.
            counts = (ctypes.c_uint32 * 12)()
            checked(
                api.QueryInformationJobObject(
                    job, 1, counts, ctypes.sizeof(counts), None
                )
            )
            return counts[10] != 0

        try:
            if api.ResumeThread(thread) == 0xFFFFFFFF:
                raise ctypes.WinError(ctypes.get_last_error())
            yield pid, running
        finally:
            if running():
                checked(api.TerminateJobObject(job, 1))
                while running():
                    time.sleep(0.05)


def force_job(session: dict) -> None:
    api = kernel()
    job = checked(api.OpenJobObjectW(0x000C, False, session["job"]))
    try:
        # JobObjectBasicProcessIdList contains two DWORDs followed by process IDs.
        buf = (ctypes.c_size_t * 66)()
        checked(api.QueryInformationJobObject(job, 3, buf, ctypes.sizeof(buf), None))
        if session["pid"] not in buf[8 // ctypes.sizeof(ctypes.c_size_t) :]:
            raise SystemExit("Session no longer owns this process")
        checked(api.TerminateJobObject(job, 1))
    finally:
        api.CloseHandle(job)


def launch_game(args: argparse.Namespace, root: Path) -> None:
    host, port = resolve_addr(args.bind, args.session)
    if not ipaddress.IPv4Address(host).is_loopback or not 0 <= port <= 65535:
        raise SystemExit("Expected a loopback IPv4 address and port")
    source = Path(args.game_dir).resolve()
    exe = find_exe(source, args.exe, args.profile)
    if exe.parent != source or exe.resolve().parent != source:
        raise SystemExit("Expected an executable directly inside game_dir")
    if not (source / "acv_d3d92_backup.dll").is_file():
        raise SystemExit("Missing ACV proxy backup")
    for output in (args.session, args.diag_dir):
        if output and Path(output).resolve().is_relative_to(source):
            raise SystemExit("Session and diagnostics must be outside game_dir")
    require_save_proxy(source)
    saves = root / "saves"
    seed_saves(source, saves, args.fresh_saves)
    # Window settings are independent of progress, including on a fresh run.
    for item in settings_files(source):
        shutil.copyfile(item, saves / item.name)
    ready_file = root / "ready"

    env = os.environ.copy()
    configure_vm(env, Path(__file__).resolve().parents[1] /
                 "profiles" / f"{args.profile}.toml" if args.profile else None)
    env["MODERN_AOI_SAVE_DIR"] = str(saves)
    env["MODERN_AOI_HARNESS"] = args.bind
    env["MODERN_AOI_HARNESS_READY"] = str(ready_file)
    env["MODERN_AOI_HEADLESS"] = "0" if args.visible else "1"
    env["MODERN_AOI_2X"] = "1" if args.scale == 2 else "0"
    if args.pack:
        env["MODERN_AOI_HD_DIR"] = str(Path(args.pack).resolve())
    if args.text_map:
        env["MODERN_AOI_TEXT_MAP"] = str(Path(args.text_map).resolve())
    if args.catalog:
        env["MODERN_AOI_ASSET_CATALOG"] = str(Path(args.catalog).resolve())
    env["MODERN_AOI_DIAG_DIR"] = ""
    if args.diag_dir:
        diag = Path(args.diag_dir).resolve()
        diag.mkdir(parents=True, exist_ok=True)
        env["MODERN_AOI_DIAG_DIR"] = str(diag)

    with game_process(exe, env, args.visible, root.name) as (pid, running):
        deadline = time.monotonic() + args.timeout
        while time.monotonic() < deadline:
            if not running():
                raise SystemExit("Game exited before the first frame")
            if ready_file.is_file():
                addr = ready_file.read_text(encoding="utf-8").strip()
                if ":" in addr:
                    try:
                        if send_cmd(
                            *resolve_addr(addr, args.session),
                            {"cmd": "ping"},
                            timeout=max(0.2, deadline - time.monotonic()),
                        ).get("frame"):
                            break
                    except (OSError, ValueError):
                        pass
            time.sleep(0.05)
        else:
            raise SystemExit(f"Timed out waiting for first frame after {args.timeout}s")

        session = {
            "job": root.name,
            "save_dir": str(saves),
            "pid": pid,
            "addr": addr,
            "exe": str(exe),
            "headless": not args.visible,
        }
        args.session.write_text(json.dumps(session, indent=2), encoding="utf-8")
        print(json.dumps({"ok": True, **session}), flush=True)
        while running():
            time.sleep(0.2)


def supervise(argv: list[str]) -> int:
    # The supervisor owns the temporary tree even if the game exits without IPC.
    proc = subprocess.Popen(
        [sys.executable, "-B", __file__, "_supervise", *argv],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    line = proc.stdout.readline()
    try:
        ok = json.loads(line).get("ok")
    except ValueError:
        ok = False
    if not ok:
        raise SystemExit(line + proc.stdout.read())
    print(line.rstrip())
    return 0


def unlabeled(elements: list[dict]) -> list[dict]:
    unique = {}
    for e in elements:
        if e.get("role") == "ui" and e.get("asset") and not e.get("desc"):
            unique.setdefault((e["asset"], tuple(e.get("tile", []))), e)
    return list(unique.values())


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    supervisor = argv[:1] == ["_supervise"]
    if supervisor:
        argv = argv[1:]
    p = argparse.ArgumentParser(
        description="Control an ACV game through modern-aoi harness IPC."
    )
    p.add_argument("--addr", help="Harness host:port (defaults to session file)")
    p.add_argument(
        "--session", type=Path, default=DEFAULT_SESSION, help="Session state file"
    )
    sub = p.add_subparsers(dest="cmd", required=True)

    sp = sub.add_parser(
        "launch",
        help="Launch a proxied ACV game with isolated saves",
    )
    sp.add_argument("game_dir")
    sp.add_argument(
        "--fresh-saves",
        action="store_true",
        help="Start with an empty private save directory",
    )
    sp.add_argument("--exe", help="Explicit executable filename inside game_dir")
    sp.add_argument("--profile", help="Profile ID under profiles/<id>.toml")
    sp.add_argument("--pack", help="Local 2x HD pack directory")
    sp.add_argument("--text-map", help="UTF-8 TSV translation map")
    sp.add_argument("--catalog", help="Asset catalog TSV (key\\trole\\tdesc)")
    sp.add_argument("--diag-dir", help="Diagnostic output directory")
    sp.add_argument(
        "--scale",
        type=int,
        choices=(1, 2),
        default=1,
        help="Native with manifest metadata (default) or 2x rendering",
    )
    sp.add_argument(
        "--visible", action="store_true", help="Keep window visible on screen"
    )
    sp.add_argument(
        "--bind", default="127.0.0.1:0", help="Bind address for harness server"
    )
    sp.add_argument("--timeout", type=float, default=60.0)

    sub.add_parser("status", help="Check device and movie state")
    sub.add_parser("ping", help="Check harness status")

    sp = sub.add_parser("snapshot", help="Fetch latest frame Pseudo-DOM snapshot")
    sp.add_argument(
        "--unlabeled",
        action="store_true",
        help="List distinct UI tiles without descriptions",
    )
    sp.add_argument("--text-only", action="store_true")
    sp.add_argument("--dialogue-mode", choices=("full", "meta"), default="full")
    sp.add_argument("--compact", action="store_true")
    sp.add_argument(
        "--raw", action="store_true", help="Keep individual quads in compact output"
    )

    sp = sub.add_parser("hover", help="Move virtual cursor to logical (x, y)")
    sp.add_argument("x", type=int)
    sp.add_argument("y", type=int)

    sp = sub.add_parser("click", help="Virtual click at logical (x, y)")
    sp.add_argument("x", type=int)
    sp.add_argument("y", type=int)
    sp.add_argument("--button", choices=("left", "right"), default="left")
    sp.add_argument("--hold", type=int, default=60, help="Hold duration in ms")

    sp = sub.add_parser("key", help="Send virtual key press")
    sp.add_argument("key", help="Key name (enter, esc, ctrl, ...) or VK code")
    sp.add_argument("--hold", type=int, default=60, help="Hold duration in ms")

    sp = sub.add_parser("wait", help="Wait for frames or UI/text change")
    sp.add_argument(
        "--mode", choices=("frames", "change", "text", "stable"), default="frames"
    )
    sp.add_argument(
        "--stable-frames",
        type=int,
        default=10,
        help="Consecutive matching frames for stable mode",
    )
    sp.add_argument(
        "--after-change",
        action=argparse.BooleanOptionalAction,
        default=True,
        help="Require a change after wait begins (stable mode)",
    )
    sp.add_argument("--count", type=int, default=1)
    sp.add_argument("--timeout", type=int, default=5000)
    sp.add_argument("--text-only", action="store_true")
    sp.add_argument("--dialogue-mode", choices=("full", "meta"), default="full")
    sp.add_argument("--compact", action="store_true")
    sp.add_argument(
        "--raw", action="store_true", help="Keep individual quads in compact output"
    )

    sp = sub.add_parser(
        "screenshot", help="Capture frame PNG (optionally masking art layers)"
    )
    sp.add_argument("path")
    sp.add_argument("--mask-art", action="store_true")
    sp.add_argument("--timeout", type=int, default=5000)

    sp = sub.add_parser("quit", help="Close the running game")
    sp.add_argument(
        "--force",
        action="store_true",
        help="Terminate the isolated game job if normal exit fails",
    )

    sp = sub.add_parser(
        "catalog-init", help="Build a neutral-role asset catalog TSV from manifest.tsv"
    )
    sp.add_argument("manifest", type=Path)
    sp.add_argument("out", type=Path)
    sp.add_argument("--no-merge", action="store_true")

    args = p.parse_args(argv)

    if args.cmd == "catalog-init":
        print(
            json.dumps(
                catalog_init(args.manifest, args.out, merge=not args.no_merge),
                ensure_ascii=False,
            )
        )
        return 0
    if args.cmd == "launch":
        if os.name != "nt":
            raise SystemExit("Game launch requires Windows")
        if not supervisor:
            return supervise(argv)
        with tempfile.TemporaryDirectory(prefix="acv-harness-") as root:
            launch_game(args, Path(root))
        return 0

    host, port = resolve_addr(args.addr, args.session)
    if args.cmd in ("ping", "status"):
        res = send_cmd(host, port, {"cmd": args.cmd})
    elif args.cmd == "snapshot":
        res = send_cmd(
            host,
            port,
            {
                "cmd": "snapshot",
                "text_only": args.text_only,
                "dialogue_mode": args.dialogue_mode,
            },
        )
        if args.unlabeled and res.get("ok"):
            res["elements"] = unlabeled(res["elements"])
        if args.compact and res.get("ok"):
            print(format_compact(res, raw=args.raw))
            return 0
    elif args.cmd == "hover":
        res = send_cmd(host, port, {"cmd": "hover", "x": args.x, "y": args.y})
    elif args.cmd == "click":
        res = send_cmd(
            host,
            port,
            {
                "cmd": "click",
                "x": args.x,
                "y": args.y,
                "button": args.button,
                "hold_ms": args.hold,
            },
        )
    elif args.cmd == "key":
        res = send_cmd(
            host,
            port,
            {"cmd": "key", "vk": parse_vk(args.key), "hold_ms": args.hold},
        )
    elif args.cmd == "wait":
        res = send_cmd(
            host,
            port,
            {
                "cmd": "wait",
                "mode": args.mode,
                "count": args.count,
                "stable_frames": args.stable_frames,
                "after_change": args.after_change,
                "timeout_ms": args.timeout,
                "text_only": args.text_only,
                "dialogue_mode": args.dialogue_mode,
            },
            timeout=max(5.0, args.timeout / 1000.0 + 5.0),
        )
        if args.compact and res.get("ok"):
            print(format_compact(res, raw=args.raw))
            return 0
    elif args.cmd == "screenshot":
        out = str(Path(args.path).resolve())
        res = send_cmd(
            host,
            port,
            {
                "cmd": "screenshot",
                "path": out,
                "mask_art": args.mask_art,
                "timeout_ms": args.timeout,
            },
            timeout=max(5.0, args.timeout / 1000.0 + 5.0),
        )
    elif args.cmd == "quit":
        try:
            res = send_cmd(host, port, {"cmd": "quit"}, timeout=3.0)
        except OSError as exc:
            res = {"ok": False, "error": str(exc)}
        if not args.addr and args.session.is_file() and os.name == "nt":
            session = json.loads(args.session.read_text(encoding="utf-8"))
            job_name = session.get("job", "")
            if (
                job_name.startswith("acv-harness-")
                and Path(session.get("save_dir", "")).parent.name == job_name
            ):
                root = Path(session["save_dir"]).parent
                deadline = time.monotonic() + 5
                while root.exists() and time.monotonic() < deadline:
                    time.sleep(0.1)
                if root.exists() and args.force:
                    force_job(session)
                    res = {"ok": True, "forced": True}
                elif root.exists():
                    res = {
                        "ok": False,
                        "error": "Game exit or temporary cleanup timed out",
                    }
    else:
        raise SystemExit(f"Unhandled command: {args.cmd}")

    print(json.dumps(res, ensure_ascii=False))
    return 0 if res.get("ok") else 1


if __name__ == "__main__":
    sys.exit(main())
