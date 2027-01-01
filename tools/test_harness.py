import json
import socket
import tempfile
import threading
import unittest
from contextlib import contextmanager, redirect_stdout
from io import StringIO
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import harness


class HarnessTests(unittest.TestCase):
    def test_only_save_files_and_save_directory_contents_are_seeded(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "source"
            nested = source / "demo.SAV" / "nested"
            nested.mkdir(parents=True)
            slot = nested / "slot.bin"
            slot.write_bytes(b"original")
            (source / "user.sav").write_bytes(b"single")
            for name in ("demo.sav.bak", "game.exe", "art.vfs", "acv_d3d92_backup.dll"):
                (source / name).write_bytes(b"excluded")
            saves = root / "saves"
            harness.seed_saves(source, saves, False)
            self.assertEqual(
                {p.name for p in saves.iterdir()}, {"user.sav", "demo.SAV"}
            )
            copied = saves / slot.relative_to(source)
            self.assertEqual(copied.read_bytes(), b"original")
            copied.write_bytes(b"changed")
            (saves / "user.sav").unlink()
            self.assertEqual(slot.read_bytes(), b"original")
            self.assertEqual((source / "user.sav").read_bytes(), b"single")
            fresh = root / "fresh"
            harness.seed_saves(source, fresh, True)
            self.assertEqual(list(fresh.iterdir()), [])
            with self.assertRaises(ValueError):
                harness.seed_saves(source, source / "nested", False)

    def test_only_engine_settings_are_included(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("Ags4.ini", "Ags5.ini", "another.ini"):
                (root / name).write_bytes(b"test")
            self.assertEqual(
                [item.name for item in harness.settings_files(root)],
                ["Ags4.ini", "Ags5.ini"],
            )

    def test_old_proxy_cannot_start_game(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            proxy = root / "acv_d3d92.dll"
            for contents in (None, b"older proxy"):
                if contents:
                    proxy.write_bytes(contents)
                with self.assertRaisesRegex(SystemExit, "save redirection"):
                    harness.require_save_proxy(root)
            proxy.write_bytes(b"modern-aoi/acv/save-redirection/v1")
            candidate = root / "candidate.dll"
            candidate.write_bytes(proxy.read_bytes() + b"new")
            with self.assertRaises(SystemExit):
                harness.require_save_proxy(root, candidate)
            proxy.write_bytes(candidate.read_bytes())
            harness.require_save_proxy(root, candidate)

    def test_vm(self):
        env = {"MODERN_AOI_SCRIPT_VM": "stale"}
        harness.configure_vm(env, None)
        self.assertNotIn("MODERN_AOI_SCRIPT_VM", env)
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "test.toml"
            p.write_text("[script_vm]\n" + "\n".join(
                f"{k} = {i}" for i, k in enumerate(harness.VM_FIELDS, 10)))
            harness.configure_vm(env, p)
            self.assertEqual(env["MODERN_AOI_SCRIPT_VM"], "a:b:c:d:e:f:10:11")
            p.write_text(p.read_text() + "\nactive_vm_offset = 32\n")
            harness.configure_vm(env, p)
            self.assertEqual(env["MODERN_AOI_SCRIPT_VM"], "a:b:c:d:e:f:10:11:20")

    def test_linked_save_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "game"
            source.mkdir()
            (root / "private").write_text("private")
            try:
                (source / "slot.sav").symlink_to(root / "private")
            except OSError:
                self.skipTest("Cannot create symbolic links")
            with self.assertRaisesRegex(ValueError, "linked save"):
                harness.seed_saves(source, root / "saves", False)

    def test_unlabeled_ui_tiles(self):
        tile = {"asset": "ui/test", "role": "ui", "tile": [0, 0, 40, 30]}
        other = dict(tile, tile=[0, 30, 40, 30])
        elements = [
            tile,
            tile,
            other,
            dict(tile, role="face"),
            dict(tile, asset="ui/known", desc="Start"),
            {"kind": "text"},
        ]
        self.assertEqual(harness.unlabeled(elements), [tile, other])

    def test_vk_parsing(self):
        self.assertEqual(harness.parse_vk("enter"), 0x0D)
        self.assertEqual(harness.parse_vk("ESC"), 0x1B)
        self.assertEqual(harness.parse_vk("ctrl"), 0x11)
        self.assertEqual(harness.parse_vk("f12"), 0x7B)
        self.assertEqual(harness.parse_vk("z"), ord("Z"))
        self.assertEqual(harness.parse_vk("0x20"), 0x20)

    def test_catalog_init_and_merge(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = root / "manifest.tsv"
            manifest.write_text(
                "archive\tentry\twidth\theight\tx\ty\tframe_w\tframe_h\tkey\tpath\tversion\tcrc32\talpha\treference\tfile\n"
                "ev\tev01.agf\t1280\t720\t0\t0\t1280\t720\tnone\tev/ev01.agf\t1\taabbccdd\tfalse\t\t1280x720-aabbccdd.png\n"
                "kao\tk01.agf\t128\t128\t0\t0\t128\t128\tnone\tkao/k01.agf\t1\t11223344\ttrue\t\t128x128-11223344.png\n"
                "chipa\tbtn.agf\t160\t88\t0\t0\t160\t44\tnone\tchipa/btn.agf\t1\t55667788\ttrue\t\t160x88-55667788.png\n",
                encoding="utf-8",
            )
            out = root / "catalog.tsv"
            res = harness.catalog_init(manifest, out)
            self.assertEqual(res["total"], 3)
            self.assertEqual(res["roles"], {"event_cg": 1, "face": 1, "ui": 1})

            # Add custom description and verify merge preserves it
            out.write_text(
                out.read_text(encoding="utf-8")
                + "chipa/btn.agf#0,0,160,44\tui\tStart button\n",
                encoding="utf-8",
            )
            res2 = harness.catalog_init(manifest, out, merge=True)
            self.assertEqual(res2["total"], 4)
            content = out.read_text(encoding="utf-8")
            self.assertIn("chipa/btn.agf#0,0,160,44\tui\tStart button", content)

    def test_compact_merges_without_mutating_snapshot(self):
        text = {"kind": "text", "text": "Example", "tag": "a", "rect": [5, 10, 10, 20]}
        button = {
            "kind": "image",
            "role": "ui",
            "asset": "ui/x",
            "desc": "Start",
            "rect": [0, 50, 16, 24],
            "tile": [0, 0, 16, 24],
        }
        elements = [
            text,
            dict(text, rect=[15, 12, 12, 20]),
            dict(text, tag="b"),
            button,
            dict(button, rect=[16, 50, 8, 24], tile=[16, 0, 8, 24]),
            dict(button, rect=[60, 50, 4, 24]),
            dict(button, desc=None, rect=[90, 50, 4, 24]),
        ]
        snap = {"elements": elements}
        raw = harness.format_compact(snap, raw=True)
        compact = harness.format_compact(snap)
        self.assertEqual(raw.count("Example"), 3)
        self.assertEqual(compact.count("Example"), 2)
        self.assertIn("(5,10,22x22) center=(16,21)", compact)
        self.assertIn("center=(12,62) ui/x tile=[0, 0, 24, 24]", compact)
        self.assertIn("center=(62,62)", compact)
        self.assertNotIn("center=(92,62)", compact)
        self.assertEqual(harness.format_compact(snap, raw=True), raw)

    def test_stable_wait_cli_forwards_reveal_policy(self):
        for flags, after in [([], True), (["--no-after-change"], False)]:
            with (
                patch.object(
                    harness,
                    "send_cmd",
                    return_value={
                        "ok": True,
                        "elements": [{"kind": "text", "text": "abc"}],
                    },
                ) as send,
                redirect_stdout(StringIO()) as output,
            ):
                self.assertEqual(
                    harness.main(
                        [
                            "--addr",
                            "127.0.0.1:1",
                            "wait",
                            "--mode",
                            "stable",
                            "--text-only",
                            "--stable-frames",
                            "3",
                            "--compact",
                            *flags,
                        ]
                    ),
                    0,
                )
            args = send.call_args.args[2]
            self.assertEqual(
                (
                    args["mode"],
                    args["stable_frames"],
                    args["after_change"],
                    args["text_only"],
                ),
                ("stable", 3, after, True),
            )
            self.assertIn("abc", output.getvalue())

    def test_stable_wait_prints_only_the_settled_reply(self):
        # The server owns frame counting. An early "change" request would
        # return the first partial line from this scripted reveal.
        def reply(host, port, payload, timeout):
            frames = ["a", "ab", "ab", "abc", "abc", "abc"]
            if payload["mode"] == "stable":
                count = payload["stable_frames"]
                end = next(
                    i
                    for i in range(count, len(frames) + 1)
                    if len(set(frames[i - count : i])) == 1
                )
            else:
                end = 1
            return {
                "ok": True,
                "frame": end,
                "elements": [{"kind": "text", "text": frames[end - 1]}],
            }

        with (
            patch.object(harness, "send_cmd", side_effect=reply),
            redirect_stdout(StringIO()) as output,
        ):
            self.assertEqual(
                harness.main(
                    [
                        "--addr",
                        "127.0.0.1:1",
                        "wait",
                        "--mode",
                        "stable",
                        "--stable-frames",
                        "3",
                    ]
                ),
                0,
            )
        result = json.loads(output.getvalue())
        self.assertEqual((result["frame"], result["elements"][0]["text"]), (6, "abc"))

    def test_compact_format_and_tcp_roundtrip(self):
        received = []
        srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        srv.bind(("127.0.0.1", 0))
        srv.listen(1)
        host, port = srv.getsockname()

        def serve_once():
            conn, _ = srv.accept()
            with conn:
                data = conn.recv(4096).decode("utf-8").strip()
                received.append(json.loads(data))
                reply = {
                    "ok": True,
                    "frame": 7,
                    "size": [1280, 720],
                    "script": "ev01/start",
                    "cursor": [100, 200],
                    "elements": [
                        {
                            "kind": "image",
                            "role": "ui",
                            "asset": "chipa/btn.agf",
                            "tile": [0, 0, 160, 44],
                            "desc": "Start",
                            "rect": [560, 400, 160, 44],
                            "color": "0xffffffff",
                        },
                        {
                            "kind": "text",
                            "role": "text",
                            "tag": "[f9S30e0u]",
                            "text": "Test line",
                            "rect": [100, 500, 600, 40],
                            "color": "0xffffffff",
                        },
                    ],
                    "popups": [],
                    "diag": {"hd_miss": 0},
                }
                conn.sendall((json.dumps(reply) + "\n").encode("utf-8"))
            srv.close()

        t = threading.Thread(target=serve_once, daemon=True)
        t.start()
        resp = harness.send_cmd(host, port, {"cmd": "snapshot", "text_only": False})
        t.join(timeout=2)
        self.assertEqual(received[0]["cmd"], "snapshot")
        compact = harness.format_compact(resp)
        self.assertIn("center=(640,422)", compact)
        self.assertIn("desc='Start'", compact)
        self.assertIn("Test line", compact)

    def test_launch_retries_transient_ping_reset(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            game = root / "game"
            game.mkdir()
            (game / "Game.exe").write_bytes(b"MZ")
            (game / "acv_d3d92_backup.dll").write_bytes(b"orig")
            (game / "acv_d3d92.dll").write_bytes(b"modern-aoi/acv/save-redirection/v1")
            session = root / "session.json"
            calls = []

            @contextmanager
            def fake_game(exe, env, visible, job):
                Path(env["MODERN_AOI_HARNESS_READY"]).write_text(
                    "127.0.0.1:42424", encoding="utf-8"
                )
                yield 999, lambda: len(calls) < 2

            def fake_send(host, port, payload, timeout=30.0):
                calls.append(timeout)
                if len(calls) == 1:
                    raise ConnectionResetError("transient reset")
                return {"ok": True, "frame": 1}

            args = SimpleNamespace(
                game_dir=str(game),
                fresh_saves=True,
                exe="Game.exe",
                profile=None,
                pack=None,
                text_map=None,
                catalog=None,
                diag_dir=None,
                scale=1,
                visible=False,
                bind="127.0.0.1:0",
                timeout=5.0,
                session=session,
            )
            work = root / "work"
            work.mkdir()
            with (
                patch.object(harness, "require_save_proxy"),
                patch.object(harness, "game_process", side_effect=fake_game),
                patch.object(harness, "send_cmd", side_effect=fake_send),
                redirect_stdout(StringIO()),
            ):
                harness.launch_game(args, work)
            self.assertEqual(len(calls), 2)
            self.assertTrue(session.is_file())


if __name__ == "__main__":
    unittest.main()
