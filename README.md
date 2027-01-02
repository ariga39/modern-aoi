# modern-aoi

Play classic 32-bit SystemAoi titles on Windows with 2× display scaling, scalable fonts and a UTF-8 translation overlay. A native GPUI launcher manages your library and installs reversible rendering proxies.

You need a legally acquired copy of each game. This project distributes no game files, assets, scripts, translations or model weights. It leaves game archives, activation and DRM untouched.

## Modern Aoi (Standalone Runtime)

Extract the Windows x86_64 release into a supported game folder, alongside the original archives. Run `modern-aoi.exe` and press **F1** to open settings.

```text
modern-aoi.exe
aoi_gdext.dll
modern-aoi.toml
modern-aoi/
  hd/             Optional HD pack (manifest.tsv and PNG files)
  translations/   Optional translation files (*.tsv)
  saves/          Independent saves, created on first start
```

Choose graphics, game text and interface language in settings. Keep your `modern-aoi/` folder and customized `modern-aoi.toml` when updating.

When original saves are detected, choose **Import Original Saves** in **F1** settings. Import merges read history and unlocks, applies supported game options and keeps existing slots unless you select overwrite. Only supported checkpoints are copied to `modern-aoi/saves/`. Original saves stay unchanged. There is no export back.

### Maken preview

The office opens after the first day event. Open Status to view materials and quests. The story unlocks training, smithing and item creation. No separate shop has been confirmed. You can move across tactical maps, travel between rooms and save in the office or dungeon. Tactical combat, enemy AI and battle settlement are still in progress.

## Compatibility

| Title | Renderer | Launch | Playtested | Notes |
| --- | --- | :---: | :---: | --- |
| 巣作りドラゴン | ADM41 | ○ | — | Indexed script lines; bitmap menu label overlay |
| グリンスヴァールの森の中 | ADM41 | ○ | — | Indexed script lines |
| DAISOUNAN | ADM40 | ○ | — | Defaults to GDI (avoids D3D11 crash) |
| 雪鬼屋温泉記 | Ags4 / ACV | ○ | — | — |
| 悪魔娘の看板料理 | Ags5 / ACV | ○ | — | — |
| アウトベジタブルズ | Ags5 / ACV | ○ | — | Position-aware main dialogue; 2× card/skill tooltips |

`○` = confirmed in 2× mode; `—` = not yet thoroughly playtested. Eight additional experimental ACV profiles in [profiles/](profiles/) default to 1× and are untested in live play; unknown games launch natively.

## Launcher Quick Start

1. [Build from source](#build--test) or run `modern-aoi-launcher.exe`. In a checkout, `modern-aoi.cmd` builds the launcher only when missing. Rebuild after source changes.
2. Add a game folder or scan its parent. Check the selected game and back up your saves before first launch.
3. Choose **2×**. Optionally verify a local pack under **HD assets** and select a TSV and font under **Translation & fonts**.
4. Launch the game and keep the original DLL backup. Before uninstalling, close the game and choose **Proxy & launch → Restore original DLL**.

In 2× mode, drag a window edge to resize or press **Alt+Enter** to toggle borderless fullscreen. For DAISOUNAN, we recommend GDI.

## Customization & Docs

- [HD Asset Pack Guide](skills/upscale-hd-pack/SKILL.md)
- [Translation Guide](skills/translate-aoi-game/SKILL.md) and [synthetic TSV template](translations/example.tsv)
- [Profiles & Translation Format](docs/architecture.md)
- [ACV Configuration](docs/acv.md) and [AGF Packs](docs/agf.md)

## Bug Reports

Enable **Diagnostic logging** in 2×, reproduce the issue, close the game and choose **Open diagnostics folder**.
Describe the steps and share only the minimum relevant, redacted rows from `session-meta.tsv` and `diag.tsv`.

## Build & Test

Use x64 Windows, rustup with the x64 MSVC host, Visual Studio 2022 Build Tools with x86 and x64 C++ support, and the Windows SDK. Run PowerShell at the repository root.

~~~powershell
rustup target add i686-pc-windows-msvc
cargo build --locked --release -p launcher -p aoi-assets
cargo build --locked --release --target i686-pc-windows-msvc -p adm41 -p adm40 -p acv
~~~

For a portable build, put `modern-aoi-launcher.exe` and `aoi-assets.exe` from `target/release/` beside `adm41.dll`, `adm40.dll` and `acv_d3d92.dll` from `target/i686-pc-windows-msvc/release/`. Optional `packs/`, `translations/` and `profiles/` go beside the executables.

Run these checks without a game installation.

~~~powershell
cargo fmt --all --check
cargo clippy --locked -p launcher --all-targets -- -D warnings
cargo clippy --locked -p aoi-assets -p adm41 -p adm40 -p probe -p acv --all-targets --target i686-pc-windows-msvc -- -D warnings
cargo test --locked -p launcher
cargo test --locked -p aoi-assets
cargo test --locked --target i686-pc-windows-msvc -p adm40 -p adm41 -p probe -p acv
cargo test --locked --release --target i686-pc-windows-msvc -p acv
~~~

## License

[PolyForm-Noncommercial-1.0.0](LICENSE)

`Required Notice: Copyright 2026 かがみ <kagami@kagami.me> (https://github.com/ariga39/modern-aoi)`

Free for personal, non-commercial use. Commercial use and resale are prohibited.
Third-party game content and model weights remain subject to their own licenses.
