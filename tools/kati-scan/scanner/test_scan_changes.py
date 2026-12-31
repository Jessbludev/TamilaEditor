"""python3 -m unittest discover -s tools/kati-scan/scanner"""

import os
import subprocess
import sys
import tempfile
import unittest

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "scan_changes.py")


class ScanChanges(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.run_git("init", "-q")
        # La línea sucia ya existente no debe contar.
        self.commit("a.rs", "let viejo = 1; // \u202e\n")

    def run_git(self, *args):
        base = ["git", "-c", "user.name=t", "-c", "user.email=t@t"]
        subprocess.run(base + list(args), cwd=self.tmp.name, check=True)

    def commit(self, name, text):
        with open(os.path.join(self.tmp.name, name), "w", encoding="utf-8") as fh:
            fh.write(text)
        self.run_git("add", "-A")
        self.run_git("commit", "-qm", "c")

    def scan(self):
        return subprocess.run([sys.executable, SCRIPT, "HEAD~1"], cwd=self.tmp.name,
                              capture_output=True, text=True)

    def test_clean_addition_passes_despite_old_findings(self):
        self.commit("a.rs", "let viejo = 1; // \u202e\nlet nuevo = 2; // señal\n")
        self.assertEqual(self.scan().returncode, 0, self.scan().stdout)

    def test_hidden_characters_fail(self):
        for bad in ("\u202e", "\u200b", "\u2028"):
            with self.subTest(codepoint=hex(ord(bad))):
                self.commit("b.rs", "let x%s = %d;\n" % (bad, ord(bad)))
                result = self.scan()
                self.assertEqual(result.returncode, 1, result.stdout)
                self.assertIn("b.rs:1:", result.stdout)


if __name__ == "__main__":
    unittest.main()
