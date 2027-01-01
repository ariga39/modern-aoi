---
name: upscale-hd-pack
description: Build, inspect, verify and mount a SystemAoi 2D 2× image pack with modern-aoi. Use for archive export, color-key halo fixes, CUDA or Vulkan upscaling, Waifu2x, and CPU-only Lanczos builds.
---

# Produce a 2× image pack

Work from the project root in PowerShell with a licensed installation. Keep archives read-only and all generated content local. Confirm the game build, available disk space, GPU backend and VRAM before committing to a full run.

## ACV packs on Ags4 and Ags5

Check the [ACV profiles](../../docs/acv.md#supported-profiles-and-verification) for the pack name. Verified `onsen`, `ryouriya` and `kaitou` builds select 2× when added with a default pack. Select 2× manually for the eight Experimental profiles.

Follow the [AGF workflow](../../docs/agf.md). Run `aoi-assets export-agf <game> <source>` on the VF2 directory, then pass that source to `tools/upscale.py` with a separate `packs/<stem>-2x` output. Keep the manifest, native BGRA CRCs, normalized paths and alpha intact. Run `aoi-assets verify2x <game> <pack>` before mounting. For CPU output use `pack2x` directly on the game directory.

Export whole cells even for tall animations and wide backgrounds. ACV selects doubled rectangles during upload. Compare `hd_tile_hits`, `hd_tile_misses`, `hd_gpu_uploads` and `hd_gpu_binds` with screenshots of tile boundaries. Use the original artwork when the source pixels differ. Stop here for ACV. The remaining workflow targets ADM.

## Export once

Substitute the actual installation path and game ID. Use fresh, separate directories for native pixels, external results and the final pack. Stop on a nonzero exit code.

~~~powershell
$game = '<path to the game folder>'
$id = 'dragon'
$source = "target/$id-source"
$external = "target/$id-upscaled"
$pack = "packs/$id-2x"
cargo build --locked --release -p aoi-assets
$assets = '.\target\release\aoi-assets.exe'
& $assets export-all $game $source
~~~

Read `manifest.tsv` as tab-separated data and process each unique `file` once. The `{W}x{H}-{CRC32}.png` name identifies the original pixels. Preserve it across stages. Keep the full canvas, sprite grid and frame positions. Cropping, padding and repacking break alignment.

## Choose a backend

Test a background, a keyed portrait and a sprite sheet first. Inspect fine lettering and tile boundaries. Reduce tile size with overlapping context if VRAM runs out. Use a new output directory when the source or model changes.

**Prepare external model inputs.** Native color keys hide RGB values such as bright green or black. A filter that mixes these values into neighboring hair or outlines produces a visible fringe. Apply the `dilate` procedure from `tools/upscale.py` before inference. Label the nearest visible pixel for every alpha-zero pixel with OpenCV's distance transform and copy its RGB into the hole. Keep partially transparent pixels as valid foreground. Fill a fully transparent frame with neutral RGB 128. Save opaque RGB results because ADM applies the original key and half-opacity mask at runtime. Do not apply alpha twice.

- **NVIDIA CUDA**. Use a project-local environment with matching CUDA PyTorch, NumPy, Pillow and OpenCV. Check `torch.cuda.is_available()` and FP16 support. Obtain authorized RealESRGAN_x4plus_anime_6B weights as `target/anime6b.pth`. The script checks SHA-256, dilates inputs, runs 4× inference with 256-pixel tiles and 32 pixels of context, then downsamples with Lanczos to exactly 2×. Existing output PNGs are skipped.
- **Vulkan**. On an AMD, Intel or NVIDIA device with a working Vulkan driver, try an external Real-ESRGAN ncnn Vulkan build. Check its device list and supported model scales. Feed pre-dilated RGB PNGs, select a compatible model and resize 4× results to 2× with Lanczos.
- **Waifu2x**. For line art or limited VRAM, try an external Waifu2x backend compatible with the machine, such as waifu2x-ncnn-vulkan. Start at 2× with denoising off or low. Compare strokes and facial details against the original. For either external tool, place exact `2W × 2H` RGB PNGs under their original names in `$external`.
- **CPU only**. Skip model inference. The Rust packer uses Lanczos3 with coverage-aware resampling of native pixels. It needs no model, Python environment or manual dilation.

For the CUDA script only, run these commands after preparing the environment.

~~~powershell
$python = '.\target\ai-env\Scripts\python.exe'
& $python -c "import torch; print(torch.cuda.is_available())"
& $python -B tools/test_upscale.py
& $python -B tools/upscale.py --source $source --out $external
~~~

## Assemble and verify

Choose one assembly command. For external results, compare the output filenames with the unique manifest keys first. Missing images can reuse existing files or fall back to Lanczos, so a passing pack can contain mixed methods.

~~~powershell
# CUDA, Vulkan or Waifu2x
& $assets pack2x-all $game $pack $external
# CPU alternative, in a fresh pack directory
# & $assets pack2x-all $game $pack
& $assets verify2x $game $pack
~~~

Resolve manifest differences, missing or extra PNGs and incorrect dimensions before use. Verification checks structure. Judge visual quality separately.

In the launcher, add the game, open **HD assets**, select the pack directory and verify it. Choose 2×. For a live check use a writable test copy because launching installs a proxy and uses the game's saves. Compare sprites on light and dark backgrounds, adjacent animation cells and UI text at both scales. Report the game build, backend, image count, fallback coverage, pack location, verification result and any visible artifacts.
