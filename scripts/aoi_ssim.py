"""RGB verification. Optional image libraries are loaded only for image operations."""

import argparse

NAME = "scikit-image.structural_similarity"
SETTINGS = {
    "data_range": 255,
    "channel_axis": -1,
    "gaussian_weights": True,
    "sigma": 1.5,
    "use_sample_covariance": False,
}
BORDER = 5  # Half the 11-pixel Gaussian window at sigma 1.5.


def metric_metadata():
    import skimage

    return {"name": NAME, "version": skimage.__version__, "settings": SETTINGS.copy()}


def _frames(ref, act):
    import numpy as np

    if (
        ref.shape != act.shape
        or ref.ndim != 3
        or ref.shape[-1] != 3
        or ref.dtype != np.uint8
        or act.dtype != np.uint8
    ):
        raise ValueError("expected matching uint8 RGB frames")


def _compare(ref, act, mask=None):
    from skimage.metrics import structural_similarity

    if min(ref.shape[:2]) <= 2 * BORDER:
        raise ValueError("SSIM needs at least 11x11 pixels")
    if mask is None:
        return float(structural_similarity(ref, act, **SETTINGS)), None
    if mask.shape != ref.shape[:2] or mask.dtype != bool:
        raise ValueError("expected a region-sized boolean mask")
    interior = (slice(BORDER, -BORDER),) * 2
    selected = mask[interior]
    if not selected.any():
        raise ValueError("mask has no valid interior window centers")
    score, pixels = structural_similarity(ref, act, full=True, **SETTINGS)
    if pixels.shape != ref.shape:
        raise ValueError("expected a per-channel SSIM map")
    return float(score), float(pixels[interior].mean(axis=-1)[selected].mean())


def compare_whole(ref_rgb, act_rgb):
    _frames(ref_rgb, act_rgb)
    return _compare(ref_rgb, act_rgb)[0]


def compare_rois(ref_rgb, act_rgb, rois, threshold=0.90):
    """Each ROI has id, x, y, width, height and an optional boolean mask of window centers."""
    _frames(ref_rgb, act_rgb)
    if not -1 <= threshold <= 1:
        raise ValueError("invalid threshold")
    results = {}
    for roi in rois:
        key = roi["id"]
        x, y, w, h = (roi[k] for k in ("x", "y", "width", "height"))
        if (
            not key
            or key in results
            or min(x, y) < 0
            or min(w, h) <= 0
            or x + w > ref_rgb.shape[1]
            or y + h > ref_rgb.shape[0]
        ):
            raise ValueError(f"invalid or duplicate ROI {key}")
        box = (slice(y, y + h), slice(x, x + w))
        region, masked = _compare(ref_rgb[box], act_rgb[box], roi.get("mask"))
        results[key] = {"region_ssim": region, "region_passed": region >= threshold}
        if masked is not None:
            results[key].update(masked_ssim=masked, masked_passed=masked >= threshold)
    return results


def structural_blobs(ref_rgb, act_rgb, blur_ksize=5, diff_thresh=25, morph_ksize=5, min_area=12):
    """Return bounding boxes and areas of connected differences."""
    import cv2

    _frames(ref_rgb, act_rgb)
    size = (blur_ksize, blur_ksize)
    diff = cv2.absdiff(cv2.GaussianBlur(ref_rgb, size, 0), cv2.GaussianBlur(act_rgb, size, 0))
    _, binary = cv2.threshold(diff.max(axis=2), diff_thresh, 255, cv2.THRESH_BINARY)
    kernel = cv2.getStructuringElement(cv2.MORPH_RECT, (morph_ksize, morph_ksize))
    closed = cv2.morphologyEx(binary, cv2.MORPH_CLOSE, kernel)
    _, _, stats, _ = cv2.connectedComponentsWithStats(closed)
    return [
        dict(zip(("x", "y", "width", "height", "area"), map(int, row)))
        for row in stats[1:]
        if row[cv2.CC_STAT_AREA] >= min_area
    ]


def self_test():
    import numpy as np

    ref = np.zeros((100, 160, 3), dtype=np.uint8)
    ref[30:60, 40:120] = 255
    assert compare_whole(ref, ref) == 1 and not structural_blobs(ref, ref)
    blank = np.zeros_like(ref)
    assert structural_blobs(ref, blank)[0]["area"] >= 80 * 30
    roi = {"id": "control", "x": 30, "y": 20, "width": 100, "height": 50}
    assert not compare_rois(ref, blank, [roi])["control"]["region_passed"]
    assert compare_whole(ref, np.roll(ref, 1, axis=1)) < 1
    for level, passed in [(62, False), (63, True)]:
        result = compare_rois(blank + 100, blank + level, [roi])["control"]
        assert abs(result["region_ssim"] - 0.90) < 0.006
        assert result["region_passed"] == passed
    mask = np.ones((50, 100), dtype=bool)
    red = ref.copy()
    red[:, :, 0] = 0
    result = compare_rois(ref, red, [dict(roi, mask=mask)])["control"]
    assert np.isclose(result["region_ssim"], result["masked_ssim"])
    mask[:] = False
    mask[0, :] = mask[25, 50] = True
    result = compare_rois(ref, red, [dict(roi, mask=mask)])["control"]
    assert np.isclose(result["masked_ssim"], (2 + 0.0001 / 1.0001) / 3)
    mask[25, 50] = False
    for invalid in (mask, mask[:, :-1], mask.astype(np.uint8)):
        try:
            compare_rois(ref, red, [dict(roi, mask=invalid)])
        except ValueError:
            continue
        raise AssertionError("invalid mask accepted")
    print(
        "Passed RGB, threshold, deletion, shift, blob and mask checks",
        metric_metadata(),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", required=True)
    parser.parse_args()
    try:
        self_test()
    except ImportError as error:
        parser.error(f"Image verification requires numpy, scikit-image and OpenCV (cv2): {error}")
