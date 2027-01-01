"""Exercise runtime selection without downloading any packages."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import start_ai


class RuntimeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()

    def test_local_then_explicit(self):
        explicit = self.root / "custom.dll"
        explicit.touch()
        env = {"ORT_DYLIB_PATH": str(explicit)}
        self.assertEqual(start_ai.runtime(self.root, True, env), explicit)
        local = self.root / "onnxruntime.dll"
        local.touch()
        self.assertEqual(start_ai.runtime(self.root, True, env), local)

    def test_reject_invalid_override(self):
        with self.assertRaisesRegex(ValueError, "ORT_DYLIB_PATH"):
            start_ai.runtime(self.root, False, {"ORT_DYLIB_PATH": "relative.so"})

    @patch("start_ai.metadata.distribution")
    def test_python_package(self, distribution):
        package = distribution.return_value
        package.version = "1.23.2"
        package.locate_file.side_effect = lambda p: self.root / p
        capi = self.root / "onnxruntime/capi"
        capi.mkdir(parents=True)
        for windows, name in [(False, "libonnxruntime.so.1.23.2"), (True, "onnxruntime.dll")]:
            (capi / name).touch()
            self.assertEqual(start_ai.runtime(self.root, windows, {}), capi / name)

    @patch("start_ai.metadata.distribution", side_effect=start_ai.metadata.PackageNotFoundError)
    def test_missing_package(self, _distribution):
        with self.assertRaisesRegex(ValueError, "pip install"):
            start_ai.runtime(self.root, False, {})


if __name__ == "__main__":
    unittest.main()
