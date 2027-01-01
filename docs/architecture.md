# Profiles and translation format

## Overview

The launcher identifies a game edition and selects the renderer for that build.
In 1× mode an installed proxy forwards rendering to the original DLL.
In 2× mode the proxy can apply a local image pack, a font and a translation map independently.

| Renderer | 2× rendering | Original DLL backup |
| --- | --- | --- |
| ADM40 / ADM41 | Doubled 2D canvas with GDI or Direct3D 11 output | `adm_backup.dll` |
| ACV | Direct3D 9 backbuffer with texture and glyph replacement | `acv_d3d92_backup.dll` |

Installing a proxy requires write access to the game folder. Keep the backup beside the proxy.
Close the game and choose **Restore original DLL** to remove the proxy.
Removing a library entry leaves the installation in place.

## Game Profiles

The launcher embeds [the profile catalog](../profiles/) at build time.
At startup it loads external `profiles/*.toml` files in this order, with later files taking precedence.

1. Checkout resource directory
2. Launcher executable directory
3. Launcher data directory

Each override replaces the entire profile by ID. Copy [an ADM profile](../profiles/dragon.toml) or [an ACV profile](../profiles/kaitou.toml), retain all editions you need and restart the launcher.
Invalid files, unknown fields and executable collisions between games stop startup. Correct or remove the offending override.

### Profile fields

Place game-wide settings before the first table. Use local filenames for executables and DLLs.

| Field | Meaning |
| --- | --- |
| `id` | Filename without `.toml`. Use lowercase ASCII letters, digits and hyphens. |
| `title` | Display name |
| `exe` | Default executable filename |
| `engine` | `adm40`, `adm41` or `acv_d3d9` |
| `pack_name` | Resource stem for `packs/<pack_name>-2x`, using the same characters as `id` |
| `save_dir` | Optional save directory name |
| `expected_assets` | Optional positive PNG count for pack checks |
| `default_backend` | Optional ADM output, `d3d11` or `gdi` |
| `dialogue_scale` | Optional ACV glyph scale in percent, 100–135, default 118 |
| `dialogue_tags` | Optional list restricting supported dialogue styles, such as `["[f9S30e0u]"]` |

### Editions and verification

Add one `[[editions]]` table per release or patch. Give it a unique `name`, an `ags_dll` and optionally an `exe` overriding the game default.
The launcher prefers the first fully verified match over an Experimental candidate.

- **ADM** requires `AGS.dll`, matching `ags_timestamp` and `ags_image_size`, the corresponding renderer and a game archive. Optional `ags_sha256` and `certified_files` add file checks.
- **ACV** requires `Ags4.dll` or `Ags5.dll`, its `ags_sha256` and an `acv_original_sha256` supported by the proxy. Without a complete matching certification, a recognized edition remains Experimental.

Use `Get-FileHash -Algorithm SHA256` on original files and record lowercase hex.
Each `certified_files` item has a `name` and `sha256`. For ACV, omit the list while testing.
After verifying rendering, input, translation and restoration, include the executable, matching Aoi and AoiCmp libraries, `pgsv.dll` and `PgsvTd.dll`.
See [ACV configuration](acv.md) for edition-specific behavior.

## Whole-Sentence TSV Contract

Save a UTF-8 file with three tab-separated columns named `context`, `source` and `target`.
Start with the [synthetic template](../translations/example.tsv). Leave unfinished targets empty.

| Context | Scope |
| --- | --- |
| `box/entry` | Match the source within a script entry |
| `box/entry#id` | Match a specific indexed occurrence when supported |
| `box/entry#id@pc` | Refine an indexed ADM match with a verified instruction position |
| `ui` | Shared interface text |

Use keys from the matching template or capture. An indexed source mismatch blocks substitution.
Preserve punctuation, full-width indentation and control tags. An untagged translation can inherit the source style.

Keep each message on one physical row. In either text field, `\n` separates consecutive calls, `\t` represents a tab and `\\` represents a backslash.
Other escapes are invalid. A literal `|` stays intact for tooltip line breaks.

For example, a two-call source `「雨が\n　降りそうだ」` can have the single target `「看起来要下雨了」`.
The renderer reflows the translation across the available calls, respecting CJK punctuation and dialogue indentation.
Unused trailing calls display blank slots. For manual breaks, use `\n` in the target no more often than in the source.

When several messages share an opening line, they must agree on its translation until a later call distinguishes them.
Use a more specific verified context for different openings. See the [translation guide](../skills/translate-aoi-game/SKILL.md) for capture and review.
