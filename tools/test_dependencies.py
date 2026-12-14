"""Ensure the maintenance policy cannot mask other advisory classes."""
import contextlib
import io
import runpy
import unittest
from pathlib import Path

policy = runpy.run_path(str(Path(__file__).with_name("check-dependencies.py")))


class DependencyPolicy(unittest.TestCase):
    def test_only_exact_maintenance_notices_are_accepted(self):
        def accepted(kind="unmaintained", advisory="RUSTSEC-2026-0370", version="5.15.1",
                     name="zvariant", vulnerabilities=None):
            entry = {"advisory": {"id": advisory}, "package": {"name": name, "version": version}}
            with contextlib.redirect_stdout(io.StringIO()):
                return policy["check_report"]({
                    "vulnerabilities": vulnerabilities or [], "warnings": {kind: [entry]}
                })

        self.assertTrue(accepted())
        self.assertFalse(accepted(kind="unsound"))
        self.assertFalse(accepted(version="5.15.2"))
        self.assertFalse(accepted(advisory="RUSTSEC-2026-0192", version="0.25.1", name="ttf-parser"))
        self.assertFalse(accepted(advisory="RUSTSEC-2024-0436", version="1.0.15", name="paste"))
        self.assertFalse(accepted(advisory="RUSTSEC-2026-0543", version="0.4.46", name="chrono"))
        self.assertFalse(accepted(advisory="RUSTSEC-9999-0001"))
        self.assertFalse(accepted(name="unrelated"))
        self.assertFalse(accepted(vulnerabilities=[{"id": "test"}]))


if __name__ == "__main__":
    unittest.main()
