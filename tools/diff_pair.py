"""Report RGB error after exact box reduction. Thresholds are regression gates."""
import argparse

import numpy as np
from PIL import Image


def compare(low, high):
    h, w, _ = low.shape
    if high.shape != (h*2, w*2, 3):
        raise ValueError("expected exactly 2x dimensions")
    small = high.reshape(h, 2, w, 2, 3).mean(axis=(1, 3))
    delta = np.abs(small - low).mean(axis=2)
    blocks = [(delta[y:y+32, x:x+32].mean(), x, y)
              for y in range(0, h, 32) for x in range(0, w, 32)]
    return delta.mean(), sorted(blocks, reverse=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("low")
    parser.add_argument("high")
    parser.add_argument("--mae", type=float, default=12)
    parser.add_argument("--block", type=float, default=45)
    args = parser.parse_args()
    mean, blocks = compare(*(np.asarray(Image.open(p).convert("RGB")) for p in (args.low, args.high)))
    worst, x, y = blocks[0]
    print(f"{args.high} MAE={mean:.3f} max32={worst:.3f} at ({x},{y})")
    for error, x, y in blocks:
        if error > args.block:
            print(f"outlier x={x} y={y} MAE={error:.3f}")
    raise SystemExit(int(mean > args.mae or worst > args.block))
