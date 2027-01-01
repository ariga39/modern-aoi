# ACV configuration

## Supported Profiles and Verification

The [compatibility table](../README.md#compatibility) lists three Verified ACV titles.
Their [profiles](../profiles/) use the pack names `onsen`, `ryouriya` and `kaitou`.
The other eight ACV profiles are Experimental and default to 1×.

Verification applies to a specific edition. The launcher checks the engine and original renderer, then compares the edition's certified files.
A recognized build with missing or mismatched certification remains Experimental.
See [game profiles](architecture.md#game-profiles) for the matching rules.

When adding a Verified game with its default pack, the launcher selects 2×.
You can also use 2× without a pack for display scaling, fonts and translations.

## Configuration

In the launcher, select **2×**, choose a local pack under **HD assets** and select a map and font under **Translation & fonts**.
Choose **Original Japanese** to disable the translation map. Turn off **Diagnostic logging** to stop recording new sessions.
In 1× the launcher disables HD, translation and logging for an installed proxy.

For direct launches, place a UTF-8 `modern-aoi.toml` beside the installed proxy DLL.
All fields are optional. Paths in the file resolve relative to that directory.

~~~toml
scale = 2
font = "Microsoft YaHei UI"
dialogue_scale = 118
fullscreen = false
# hd_dir = "pack"
# text_map = "local.tsv"
# diag_dir = "logs"
~~~

Environment variables override individual file settings. Unset variables inherit the file settings, then built-in defaults apply.
The launcher passes its choices through the environment and never writes this file.
An empty map or diagnostics variable explicitly disables that feature even if the file specifies a path.
Invalid TOML or unknown fields cause the proxy to ignore the file.

| Environment variable | File field | Effect |
| --- | --- | --- |
| `MODERN_AOI_2X` | `scale` | Environment `1` enables 2× and `0` selects 1×. Use `2` or `1` in the file. |
| `MODERN_AOI_HD_DIR` | `hd_dir` | Local [AGF pack](agf.md) directory. Selecting a pack enables HD unless explicitly disabled. |
| `MODERN_AOI_TEXT_MAP` | `text_map` | UTF-8 contextual TSV |
| `MODERN_AOI_FONT` | `font` | Installed font family. Defaults to Microsoft YaHei UI in HD. |
| `MODERN_AOI_DIALOGUE_SCALE` | `dialogue_scale` | Glyph size in percent, 100–135, default 118 |
| `MODERN_AOI_FULLSCREEN` | `fullscreen` | Environment `1` or file `true` starts borderless fullscreen. |
| `MODERN_AOI_DIAG_DIR` | `diag_dir` | Existing writable directory for standalone logs. Use a fresh folder per run. |

## Rendering and Typography

The 2× backbuffer preserves the game's aspect ratio when the window is resized.
Press **Alt+Enter** to switch between windowed and borderless fullscreen.

A managed 256 MiB cache evicts the least recently used artwork first.
Transition snapshots use a separate two-frame cache so a scene change can reuse the full-resolution image without displacing artwork.

Supported dialogue styles use 2× glyphs while retaining the original character positions and reveal timing.
Card and skill tooltips tagged `[s4r32]`, `[s4r30]` or `[s4c7e0r30]` also use 2× glyphs.
Keep literal `|` separators for tooltip line breaks. Other controls retain native rendering.

Translation scope is independent of font rendering. Prefixes `[rs`, `[s4r`, `[s4c`, `[s5c`, `[s6c` and `[S22` select explicit `ui` translations.
For dialogue split across calls, join the source lines with `\n` and translate once.
[Whole-sentence reflow](architecture.md#whole-sentence-tsv-contract) preserves punctuation and blanks unused lines.

## Diagnostic Sessions

Enable **Diagnostic logging**, launch in 2× and reproduce the issue.
Close the game and select **Open diagnostics folder**. Each launch uses a separate folder under `<data>/<id>-diag/`.

Start with `session-meta.tsv` to confirm the edition, pack, map, font and display settings.
In `diag.tsv` use elapsed milliseconds (`ms=`) to find events near the problem.

| Symptom | What to check in `diag.tsv` |
| --- | --- |
| Black screen or resize issue | Compare `CreateDevice` and `Reset` results with early `Present` rows, client size and visibility. |
| Missing translation | Check `translation_miss`, `context_unresolved`, `context_ambiguous` and `translation_stale_source` against the map. |
| Unexpected line breaks | Compare `translation_hit_multiline` and `translation_suppressed_lines` with the source calls. |
| Missing or rough glyphs | Check `text_skip` for the character and reason. Compare `hd_text_uploads`, `hd_text_binds` and `hd_text_fallbacks`. |
| Missing artwork | Match `hd_miss_detail` against the manifest and compare `hd_gpu_uploads` with `hd_gpu_binds`. |

Logs may contain dialogue and local filenames. Review them locally and share only the relevant redacted rows.
