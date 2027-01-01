"""Build an Aoi 2x pack from export-all or export-agf output on CUDA."""
import argparse
import csv
import hashlib
import time
from pathlib import Path

import cv2
import numpy as np
import torch
from PIL import Image
from torch.nn import functional as F

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "target/upscale-source"
OUT = ROOT / "packs/dragon-2x"
WEIGHTS = ROOT / "target/anime6b.pth"
SHA256 = "f872d837d3c90ed2e05227bed711af5671a6fd1c9f7d7e91c911a61f155e99da"


def dilate(rgba):
    # Propagate the nearest visible RGB through the entire key region.
    # Half-transparent pixels are valid colors. ADM applies their mask later.
    rgb = rgba[:, :, :3].copy()
    holes = rgba[:, :, 3] == 0
    if holes.all():
        rgb.fill(128)
    elif holes.any():
        _, labels = cv2.distanceTransformWithLabels(
            holes.astype(np.uint8), cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL
        )
        rgb[holes] = rgb[~holes][labels[holes] - 1]
    return rgb


def coverage2x(alpha):
    """Match the AGF pixel-center filter without quantizing between axes."""
    a = np.pad(alpha.astype(np.uint16), 1, mode="edge")
    h, w = alpha.shape
    rows = np.empty((h + 2, 2 * w), dtype=np.uint16)
    rows[:, 0::2] = 3 * a[:, 1:-1] + a[:, :-2]
    rows[:, 1::2] = 3 * a[:, 1:-1] + a[:, 2:]
    out = np.empty((2 * h, 2 * w), dtype=np.uint8)
    out[0::2] = (3 * rows[1:-1] + rows[:-2] + 8) // 16
    out[1::2] = (3 * rows[1:-1] + rows[2:] + 8) // 16
    return out


def load_model():
    if hashlib.sha256(WEIGHTS.read_bytes()).hexdigest() != SHA256:
        raise ValueError("Unexpected RealESRGAN_x4plus_anime_6B weights")
    tensors = torch.load(WEIGHTS, map_location="cpu", weights_only=True)["params_ema"]
    for name, value in tensors.items():
        value = value.cuda().half()
        if value.ndim == 4:
            value = value.contiguous(memory_format=torch.channels_last)
        tensors[name] = value

    def conv(x, name):
        return F.conv2d(x, tensors[name + ".weight"], tensors[name + ".bias"], padding=1)

    def act(x):
        return F.leaky_relu(x, 0.2, inplace=True)

    def rrdb(x, block):
        start = x
        for layer in range(1, 4):
            prefix = f"body.{block}.rdb{layer}.conv"
            features = [x]
            for i in range(1, 5):
                features.append(act(conv(torch.cat(features, 1), prefix + str(i))))
            x = x + 0.2 * conv(torch.cat(features, 1), prefix + "5")
        return start + 0.2 * x

    def predict(x):
        base = conv(x, "conv_first")
        x = base
        for block in range(6):
            x = rrdb(x, block)
        x = base + conv(x, "conv_body")
        for stage in ("conv_up1", "conv_up2"):
            x = act(conv(F.interpolate(x, scale_factor=2, mode="nearest"), stage))
        return conv(act(conv(x, "conv_hr")), "conv_last")

    return predict


@torch.inference_mode()
def upscale(rgb, predict):
    h, w = rgb.shape[:2]
    canvas = np.empty((4*h, 4*w, 3), dtype=np.uint8)
    # Bound activation memory even for tall animation atlases.
    tile, halo = 256, 32
    for y in range(0, h, tile):
        for x in range(0, w, tile):
            t, l = max(y-halo, 0), max(x-halo, 0)
            b, r = min(y+tile, h), min(x+tile, w)
            patch = torch.from_numpy(rgb[t:b+halo, l:r+halo]).cuda().half() / 255
            out = predict(patch.permute(2, 0, 1).unsqueeze(0))[0]
            out = out[:, 4*(y-t):4*(b-t), 4*(x-l):4*(r-l)]
            if not torch.isfinite(out).all():
                raise ValueError("Non-finite network output")
            pixels = out.clamp_(0, 1).mul_(255).round_().byte()
            canvas[4*y:4*b, 4*x:4*r] = pixels.permute(1, 2, 0).cpu().numpy()
    return Image.fromarray(canvas).resize((2*w, 2*h), Image.Resampling.LANCZOS)


def compare(rows):
    baseline = ROOT / "target/upscale-baseline"
    if not baseline.is_dir():
        return
    evidence = ROOT / "target/upscale-comparison"
    evidence.mkdir(exist_ok=True)
    for row in rows:
        stem = Path(row["entry"]).stem
        if (row["archive"], stem) not in {
            ("ev", "ev001a0"), ("st", "ta01a00"),
            ("chip", "buil00a"), ("chip", "tit_b01"),
        }:
            continue
        name = row["file"]
        with Image.open(SOURCE / name) as source:
            w, h = source.size
            alpha = source.getchannel("A").resize((2*w, 2*h), Image.Resampling.NEAREST)
        pair = Image.new("RGB", (4*w, 2*h), (94, 96, 104))
        for i, folder in enumerate([baseline, OUT]):
            with Image.open(folder / name) as frame:
                pair.paste(frame.convert("RGB"), (2*w*i, 0), alpha)
        pair.save(evidence / f"{stem}.png")


def main():
    global SOURCE, OUT
    cli = argparse.ArgumentParser()
    cli.add_argument("--source", type=Path, default=SOURCE)
    cli.add_argument("--out", type=Path, default=OUT)
    args = cli.parse_args()
    SOURCE, OUT = args.source, args.out
    start = time.monotonic()
    print(torch.cuda.get_device_name(), WEIGHTS.name, flush=True)
    predict = load_model()
    OUT.mkdir(parents=True, exist_ok=True)
    manifest = SOURCE / "manifest.tsv"
    with manifest.open(encoding="utf-8") as stream:
        rows = list(csv.DictReader(stream, delimiter="\t"))
    agf = bool(rows and "alpha" in rows[0])
    files = list(dict.fromkeys(row["file"] for row in rows))
    for i, name in enumerate(files, 1):
        if Path(name).name != name or not name.endswith(".png"):
            raise ValueError("Invalid pack filename")
        dest = OUT / name
        if dest.exists():
            continue
        with Image.open(SOURCE / name) as image:
            rgba = np.asarray(image.convert("RGBA"))
            rgb = dilate(rgba)
        result = upscale(rgb, predict)
        if agf:
            result.putalpha(Image.fromarray(coverage2x(rgba[:, :, 3])))
        tmp = dest.with_suffix(".part")
        result.save(tmp, format="PNG", compress_level=2)
        tmp.replace(dest)
        if i == 1 or i % 50 == 0:
            print(i, name, round(time.monotonic()-start, 2), flush=True)
    (OUT / manifest.name).write_bytes(manifest.read_bytes())
    print(len(files), "done in seconds", round(time.monotonic()-start, 2))
    if OUT == ROOT / "packs/dragon-2x":
        compare(rows)


if __name__ == "__main__":
    main()
