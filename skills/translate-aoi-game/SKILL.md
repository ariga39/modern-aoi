---
name: translate-aoi-game
description: Create and QA UTF-8 translation maps for SystemAoi games in modern-aoi. Use for AOIBOX8 and VFS indexing, batch script translation, renderer capture, missing dynamic text, glyph tags and overflow checks.
---

# Translate a SystemAoi game

Combine batch translation with runtime checks. Use authorized local game data and keep raw scripts, captures and saves private. Work on a writable test copy for live sessions because 2× installs a proxy and uses the game's saves.

The [coverage matrix](../../README.md#compatibility) lists six Verified builds. 巣作りドラゴン, グリンスヴァールの森の中 and DAISOUNAN use ADM. 雪鬼屋温泉記, 悪魔娘の看板料理 and アウトベジタブルズ use ACV. The other eight ACV profiles remain Experimental.

For [whole sentences](../../docs/architecture.md#whole-sentence-tsv-contract), join consecutive source calls in the same entry with literal `\n`. Translate the sentence once on that physical TSV row. Automatic CJK kinsoku reflow keeps punctuation with the surrounding text and pads unused calls with blank slots. Explicit target breaks must fit the source call count. Preserve literal pipes, escape tabs as `\t` and backslashes as `\\`.

## ACV dialogue on Ags4 and Ags5

Check the [ACV profile](../../docs/acv.md#supported-profiles-and-verification) for your edition. Turn on **Diagnostic logging** and run a private copy in 2×. Choose **Open diagnostics folder** for the latest launch under `<data>/<id>-diag/<id>-YYYYMMDD-HHMMSS-mmm/`. Inspect distinct `translation_miss` rows in `diag.tsv` for script and classified UI misses, including context, escaped source and caller when available.

In `captured_text.tsv`, use field six as context and field five as source. Confirm dialogue against a matching thread and the `box_directory` and `script_read` events in `diag.tsv`. Skip ambiguous or unresolved entries.

Save a local map following [the synthetic template](../../translations/example.tsv) as UTF-8 with tab-separated `context`, `source`, `target` columns. Preserve leading tags exactly or omit them from both text columns. Preserve full-width spaces. Use `ui` only for confirmed UI prompts. Replay each entry, check `translation_hit_context` separately from `translation_hit_ui`, and require zero legacy hits. An uncovered entry or UI line is an ordinary miss. Reserve stale-source diagnosis for indexed fields. Verify that identical lines in different entries stay separate. Check font width and clipping.

Choose a three-call sentence in your own map with a two-line translation. Verify that three calls become two visible lines with no Japanese left in the last slot. Check `translation_hit_multiline` and `translation_suppressed_lines`. Inspect progressive reveal and history. Supported dialogue and [tooltip styles](../../docs/acv.md#rendering-and-typography) use 2× glyphs. Check `hd_text_binds` and `hd_text_fallbacks`, and compare menus and prompts for unchanged rendering. Adjust `MODERN_AOI_DIALOGUE_SCALE` within 100–135 percent if needed.

Stop here for ACV. The remaining workflow targets ADM.

## Collect a baseline

In **Translation & fonts**, select **Original Japanese** and enable **Diagnostic logging**. Start in 2×, even without an image pack. Exercise dialogue, LOG, menus and a branch with variable names or counters. Disable skip. Close the game, choose **Open diagnostics folder** and archive both `captured_text.tsv` and `diag.tsv` per session. The ADM proxy rewrites snapshots and caps the capture at 4,096 distinct rows. Use short sessions and copy results before relaunching.

## Batch route

Use a fresh output directory for each pass. Keep the generated templates separate from reviewed translations. The first command exports all supported event pools. The second merges one or more renderer snapshots, preserving the first occurrence of each exact key. The last command retains the older capture-only workflow.

~~~powershell
$game = Join-Path $env:MODERN_AOI_GAMES_ROOT dragon
$work = 'target/translation-work'
cargo run --locked --release -p aoi-assets -- extract-script $game "$work/pools"
cargo run --locked --release -p aoi-assets -- extract-script $game "$work/merged" "$work/intro/captured_text.tsv" "$work/log/captured_text.tsv"
cargo run --locked --release -p aoi-assets -- extract-text $game "$work/intro/captured_text.tsv" "$work/observed"
~~~

- Inspect `box-index.tsv` for every scenario entry in `box.vfs`. 巣作りドラゴン and グリンスヴァールの森の中 support batch extraction. DAISOUNAN supports indexing and snapshot merging only, so supply at least one capture.
- Group `script.tsv` by box and entry. The zero-based string ID and byte offset inside the box identify each occurrence. Japanese fields include dialogue, choices and speaker labels. ASCII-only identifiers and blank records are excluded. Keep runtime substitutions and control tokens intact and verify their actual expanded forms against captures.
- Translate a copy of `context-template.tsv` for 巣作りドラゴン and グリンスヴァールの森の中. For DAISOUNAN, collect distinct nonempty `context` and `source` pairs from complete `glyph_run` captures. The legacy `template.tsv` contains the distinct original fields followed by additional exact renderer keys from `screen`, `cell_line` and `glyph_run`. Tagged and plain keys can coexist. Check typewriter prefixes, dynamic labels, bitmap buttons and context-dependent names manually. The older `extract-text` command writes `observed.tsv` and the index.
- Count distinct sentences separately from pool fields and repeated calls.

## Write the map

Follow [the synthetic example](../../translations/example.tsv). Save UTF-8 with a header of `context`, `source` and `target` separated by literal tabs. Leave unfinished targets empty. Keep tabs and newlines out of fields. Resolve conflicting translations before publishing. Keep legacy global two-column maps separate.

- 巣作りドラゴン accepts `box/entry#id@pc` from a verified capture. グリンスヴァールの森の中 and 巣作りドラゴン accept `box/entry#id` from the pool template. All three support `box/entry`. DAISOUNAN identifies only a unique live entry. Never invent a position from draw order or line offsets. Identical text may have different targets in different entries.
- Reserve `ui` for verified interface rows. Leave unknown contexts untranslated. Check `translation_stale_source` and `context_ambiguous` before changing a source or broadening a key. An indexed source mismatch blocks fallback.
- Preserve exact source punctuation, full-width U+3000 indentation and renderer line boundaries. Keep corresponding indentation in the target. Group calls that form a single sentence with `\n`. Review repeated short labels within each entry.
- Exact tagged keys take precedence over the plain body. A plain target inherits the source styles by relative character position. Use explicit target markup to place highlights accurately after reordering a sentence. For example, `<s6c7e0>First <s5c4u>highlight` starts in white and switches to smaller yellow text. Adjacent tags such as `<s6><c7>` also work.
- Use one digit per size, color or outline. The proxy accepts the AGS full-width marker `u` without changing Unicode text or adding an underline. Unknown commands, malformed tags and unsupported line controls keep native rendering. Keep multi-line translations on one TSV line so the renderer can wrap within the actual rectangle.

## Runtime route and acceptance

Use **Add TSV**, select the completed map and choose a font covering the target script. Keep capture enabled and replay each scene at 2×. Compare `source` with `rendered` in **Open capture**. Review dynamic strings, names, split lines, history and menu states. Add missing exact runs to the working set and repeat the batch pass without overwriting reviewed translations.

Compare a translated scene at 2× with the same scene in Original mode. Check `translation_hit_context` and require zero `translation_hit_legacy` for contextual maps. For labels baked into images, check the pack path and `hd_hit_by_path`.

Read `translation_hits`, `translation_misses` and `overflow` in the final `diag.tsv`. Confirm known translations produced hits, investigate misses and require `overflow=0`. Check `wrapped_lines`, `fitted_lines`, `unsupported_markup` and resolved temporary clips separately. An unknown tag or a box too small at the minimum readable size falls back to native text. Inspect dialogue, names and LOG visually for missing glyphs, wrapping and clipping. Shorten overflowing translations or adjust the font and rerun. Report tested scenes, remaining gaps and the path to the reviewed map. Unvisited branches remain unverified.
