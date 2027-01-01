# AGF packs

## Build and Verify a Pack

Use PowerShell at the repository root. Choose a separate output directory for each game edition.
The CPU workflow needs no running game, graphics device or model.

~~~powershell
$game = '<path to the game folder>'
$pack = 'packs/onsen-2x'
cargo build --locked --release -p aoi-assets
$assets = './target/release/aoi-assets.exe'
~~~

Replace `onsen` with the game's `pack_name` from its [profile](../profiles/).

**CPU** builds the pack directly with coverage-aware Lanczos resizing.

~~~powershell
& $assets pack2x $game $pack
~~~

**CUDA** is an alternative that requires the Python environment and model described in the [HD asset guide](../skills/upscale-hd-pack/SKILL.md#choose-a-backend).
Export native cells first, then upscale them into a separate directory.

~~~powershell
$source = 'target/agf-source'
& $assets export-agf $game $source
& ./target/ai-env/Scripts/python.exe -B tools/upscale.py --source $source --out $pack
~~~

The Python tool skips existing PNGs when resuming. Start fresh if you change the source or model.
Verify the finished pack against the same installation for either workflow.

~~~powershell
& $assets verify2x $game $pack
~~~

Select the verified directory under **HD assets** and launch in [ACV 2× mode](acv.md).
Inspect animation frames, transparent edges and wide backgrounds for visible seams.

## Manifest and Alpha Contract

Keep the exported UTF-8 `manifest.tsv` and PNG filenames unchanged.
Each row maps a normalized lowercase resource path to a file. Multiple paths can share one PNG when dimensions and native BGRA CRC32 match.

The stored width and height include padding. Frame dimensions and origins describe the logical content.
Scale the entire cell to exactly twice its stored width and height. Keep the frame grid intact.

AGF uses straight RGBA. Preserve source RGB under transparent pixels.
The CUDA tool extends visible colors into transparent regions before processing RGB, then restores separately interpolated alpha.
Both workflows use the same pixel-center bilinear alpha coverage.

`verify2x` checks the manifest against native cells, rejects missing or extra PNGs and checks dimensions and every alpha sample.
Review RGB quality separately, especially small lettering and fine outlines.
