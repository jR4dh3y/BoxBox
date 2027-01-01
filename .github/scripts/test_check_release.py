import re
import unittest
from pathlib import Path
from xml.etree import ElementTree

from check_release import validate_version


class ReleaseTests(unittest.TestCase):
    def test_appimagehub_name(self):
        root = Path(__file__).resolve().parents[2]
        # The catalog takes the first H1 or H2, even when it is a section title.
        headings = re.findall(r"^#{1,2}\s+(.+)$", (root / "README.md").read_text(), re.MULTILINE)
        self.assertEqual(headings[:1], ["BoxBox"])
        metadata = ElementTree.parse(root / "desktop/packaging/dev.radhey.BoxBox.metainfo.xml")
        self.assertEqual(metadata.findtext("name"), "BoxBox")
        self.assertEqual(metadata.findtext("launchable[@type='desktop-id']"), "dev.radhey.BoxBox.desktop")

    def test_version_and_tag_match(self):
        validate_version("v0.3.2", "0.3.2")
        validate_version("v0.3.2-rc.1", "0.3.2-rc.1")

    def test_wrong_or_unsafe_tag_is_rejected(self):
        for tag in ["v0.3.1", "master", "v0.3.2/path", "v0.3.2;echo bad"]:
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                validate_version(tag, "0.3.2")
