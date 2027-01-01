import unittest

import numpy as np
import torch
from PIL import Image

from upscale import coverage2x, dilate, upscale


class UpscaleTests(unittest.TestCase):
    def test_agf_alpha(self):
        alpha = np.array([[0, 255], [128, 0]], dtype=np.uint8)
        result = coverage2x(alpha)
        self.assertEqual(result[0].tolist(), [0, 64, 191, 255])
        self.assertEqual(result[1, 1], (3 * 255 + 3 * 128 + 8) // 16)
        self.assertTrue((coverage2x(alpha[1:, :1]) == 128).all())

    def test_dilate_preserves_half_opacity_rgb(self):
        source = np.full((21, 41, 4), [123, 255, 123, 0], dtype=np.uint8)
        source[10, 10] = [210, 55, 18, 128]
        source[10, 30] = [20, 40, 60, 255]
        rgb = dilate(source)
        self.assertTrue((rgb[:, :20] == [210, 55, 18]).all())
        self.assertTrue((rgb[:, 21:] == [20, 40, 60]).all())

    @unittest.skipUnless(torch.cuda.is_available(), "CUDA required")
    def test_tile_crop_and_channel_order(self):
        rgb = np.random.default_rng(0).integers(256, size=(261, 307, 3), dtype=np.uint8)
        expected = Image.fromarray(rgb.repeat(4, 0).repeat(4, 1))
        expected = expected.resize((614, 522), Image.Resampling.LANCZOS)
        actual = upscale(rgb, lambda x: torch.nn.functional.interpolate(x, scale_factor=4))
        self.assertEqual(actual.tobytes(), expected.tobytes())


if __name__ == "__main__":
    unittest.main()
