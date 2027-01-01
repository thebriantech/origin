"""Offline tests of the model downloader shipped in core archives."""
import hashlib
import io
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import fetch_vision as setup


class ModelSetup(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "models"
        data = b"test weights"
        digest = hashlib.sha256(data).hexdigest()
        files = {name + "/weights": digest for name in setup.REVISIONS}
        hashes = patch.object(setup, "SHA256", files)
        hashes.start()
        self.addCleanup(hashes.stop)
        network = patch.object(setup.urllib.request, "urlopen",
                               side_effect=lambda *_a, **_k: io.BytesIO(data))
        self.download = network.start()
        self.addCleanup(network.stop)

    def test_default_and_legacy_benchmark(self):
        setup.fetch(self.root)
        self.assertEqual([p.name for p in self.root.iterdir()], ["siglip2"])
        setup.fetch(self.root, True)
        self.assertEqual({p.name for p in self.root.iterdir()}, {"clip", "siglip2", "multilingual"})
        self.assertEqual(self.download.call_count, 3)

    def test_select_and_reuse(self):
        for check in (False, True, False):
            setup.fetch(self.root, models=["language", "sound"], check=check)
        self.assertEqual({p.name for p in self.root.iterdir()}, {"multilingual", "clap"})
        self.assertEqual(self.download.call_count, 2)

    def test_offline_reports_all_missing_files(self):
        with self.assertRaises(ValueError) as error:
            setup.fetch(self.root, models=["vision", "sound"], check=True)
        for name in ("siglip2", "clap"):
            self.assertIn(name, str(error.exception))
        self.assertFalse(self.root.exists())
        self.download.assert_not_called()

    def test_reject_corrupt_download_and_preserve_existing_file(self):
        self.download.side_effect = lambda *_a, **_k: io.BytesIO(b"bad")
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            setup.fetch(self.root)
        dest = self.root / "siglip2/weights"
        self.assertFalse(dest.exists())
        dest.write_bytes(b"keep")
        for check in (True, False):
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                setup.fetch(self.root, check=check)
        self.assertEqual(dest.read_bytes(), b"keep")
        self.download.assert_called_once()


if __name__ == "__main__":
    unittest.main()
