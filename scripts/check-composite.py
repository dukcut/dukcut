"""Numerical checks for the optional compositor. Run with the Cycles Python."""
import json
from pathlib import Path
import tempfile
import unittest

import cv2
import numpy as np
import OpenEXR

import composite as comp


class TestFinish(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.flat = {"source": "flat.exr"}
        self.layer = {"source": "passes_%04d.exr"}
        self.tile = np.ones((16, 24), np.float32)
        self.rgba = self.tile[:, :, None] * np.array([2, 0.25, 0.125, 0.5], 'f')
        self.write("flat.exr", {"RGBA": self.rgba})
        planes = {"Combined." + c: self.rgba[:, :, i].copy() for i, c in enumerate("RGBA")}
        planes["Depth.Z"] = self.tile * 2
        planes["IndexOB.X"] = self.tile.copy()
        planes["IndexOB.X"][:, 12:] = 2
        for c in "XYZ":
            planes["Normal." + c] = self.tile * int(c == "Z")
        for c in "RGB":
            planes["AO." + c] = self.tile * 0.25
            planes["Emit." + c] = self.tile * 0.5
        self.write("passes_0001.exr", {"World." + k: v for k, v in planes.items()})

    def write(self, name, channels):
        with OpenEXR.File({}, channels) as f:
            f.write(str(self.root / name))

    def composite(self, *layers, **kwargs):
        return comp.compose(self.root, dict(layers=layers, **kwargs), 1)

    def test_linear_over_and_add(self):
        out = self.composite(self.flat, self.layer)
        np.testing.assert_allclose(out, self.rgba * 1.5)
        glow = self.composite(self.flat, dict(self.layer, mode="add", opacity=0.5, **{"pass": "Emit"}))
        np.testing.assert_allclose(glow[:, :, :3], self.rgba[:, :, :3] + 0.25)
        np.testing.assert_array_equal(glow[:, :, 3], self.rgba[:, :, 3])

    def test_coverage_normal_relight_and_ao(self):
        out = self.composite(dict(self.layer, objects=[2], light=[0, 0, 1], ao=1))
        np.testing.assert_array_equal(out[:, :12], 0)
        np.testing.assert_allclose(out[:, 12:, :3], self.rgba[:, 12:, :3] * 0.5)
        np.testing.assert_allclose(out[:, 12:, 3], 0.5)

    def test_depth_and_vectors(self):
        point = np.zeros_like(self.rgba)
        point[8, 12] = 1
        focus = self.tile[:, :, None] * 3
        np.testing.assert_array_equal(comp.defocus(point, focus, 3, 6), point)
        self.assertLess(comp.defocus(point, focus, 9, 6)[8, 12, 0], 0.2)
        vectors = np.zeros_like(point)
        vectors[:, :, [0, 2]] = 8
        moved = comp.motion(point, vectors, 1)
        self.assertGreater(moved[8, 10, 0], 0)
        self.assertGreater(moved[8, 14, 0], 0)
        self.assertEqual(moved[7, 12, 0], 0)

    def test_master_is_unclipped_and_display_lut_is_separate(self):
        (self.root / "black.cube").write_text("LUT_1D_SIZE 2\n0 0 0\n0 0 0\n")
        spec = dict(layers=[self.flat], first=1, last=1, fps="24000/1001",
                    exposure=1, view="AgX", lut="black.cube")
        recipe = self.root / "recipe.json"
        recipe.write_text(json.dumps(spec))
        comp.run(recipe, self.root)
        project = json.loads((self.root / "project.json").read_text())
        self.assertEqual(project["output"]["background"], "transparent")
        self.assertEqual(project["output"]["fps"], "24000/1001")
        png = cv2.imread(str(self.root / "shot_0001.png"), cv2.IMREAD_UNCHANGED)
        self.assertEqual(png.dtype, np.uint16)
        np.testing.assert_array_equal(png[:, :, :3], 0)
        self.assertEqual(png[0, 0, 3], 32768)
        master = comp.read(self.root / "linear_0001.exr")
        self.assertEqual(master["R"].dtype, np.float32)
        np.testing.assert_array_equal(master["R"], 4)
        np.testing.assert_array_equal(master["A"], 0.5)

    def test_grain_repeats_and_highlights_spread(self):
        a = np.zeros_like(self.rgba)
        a[6:10, 10:14] = [8, 2, 1, 1]
        comp.finish(a, dict(bloom=1, flare=0.1, aberration=0.25))
        self.assertGreater(a[5, 12, 0], 0)
        processor, lut = comp.processors(self.root, {})
        def grain(frame):
            return comp.deliver(self.rgba, processor, lut, {"grain": 0.04}, frame)
        np.testing.assert_array_equal(grain(1), grain(1))
        self.assertFalse(np.array_equal(grain(1), grain(2)))

    def test_missing_pass_and_invalid_controls(self):
        for layer in [dict(self.flat, ao=1), dict(self.flat, shutter=1),
                      dict(self.layer, focus=4), dict(self.layer, opacity=2),
                      dict(self.flat, mode="bad"), dict(self.layer, unknown=1)]:
            with self.assertRaises(ValueError):
                self.composite(layer)


if __name__ == "__main__":
    unittest.main()
