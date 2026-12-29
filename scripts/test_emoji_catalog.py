"""Verify the shared offline icon index against the strictest host limits."""
from pathlib import Path
import unittest


CATALOG = Path(__file__).resolve().parents[1] / "assets" / "emoji.tsv"


class EmojiCatalog(unittest.TestCase):
    def test_portable_search_index(self):
        groups = []
        seen = set()
        for number, line in enumerate(CATALOG.read_text(encoding="utf-8").splitlines(), 1):
            with self.subTest(row=number):
                group, glyph, terms = line.split("\t")
                if not groups or groups[-1] != group:
                    groups.append(group)
                self.assertEqual(glyph, glyph.strip())
                self.assertGreater(len(glyph.encode()), 1)
                self.assertLessEqual(len(glyph.encode()), 48)  # iOS
                self.assertNotIn("\ufffd", glyph)
                # Collapse text/emoji variation selectors for duplicate detection only.
                key = glyph.replace("\ufe0f", "").replace("\ufe0e", "")
                self.assertNotIn(key, seen)
                seen.add(key)
                self.assertRegex(terms, r"[一-鿿]")
                self.assertRegex(terms, r"[a-z]+")
                self.assertEqual(terms, terms.lower())  # Desktop folds the query only.
        self.assertEqual(groups, ["常用", "表情", "自然", "美食", "活动", "旅行", "物品", "符号"])
        self.assertGreaterEqual(len(seen), 1500)
