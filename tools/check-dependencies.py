"""Check the locked workspace against RustSec and the reviewed maintenance notices."""
import argparse
import json
import subprocess
import sys
from pathlib import Path


# A new version or advisory requires a fresh review, even for the same crate.
REVIEWED = {
    ("RUSTSEC-2026-0370", "zvariant", "5.15.1"): "Linux D-Bus and AT-SPI",
    ("RUSTSEC-2026-0371", "zbus_names", "4.3.5"): "Linux D-Bus and AT-SPI",
    ("RUSTSEC-2026-0372", "zvariant_derive", "5.15.1"): "zvariant procedural macros",
}


def check_report(report):
    passed = not report["vulnerabilities"]
    for kind, notices in report["warnings"].items():
        for notice in notices:
            package = notice["package"]
            key = notice["advisory"]["id"], package["name"], package["version"]
            reason = REVIEWED.get(key) if kind == "unmaintained" else None
            print(f"{kind}: {key[1]} {key[2]} ({key[0]}) — {reason or 'review required'}")
            if not reason:
                passed = False
    return passed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true", help="Use the local advisory database")
    args = parser.parse_args()
    cmd = ["cargo", "deny", "--format", "json", "--locked", "--workspace"]
    if args.offline:
        cmd.append("--offline")
    cmd.extend(["check", "--audit-compatible-output", "-W", "unmaintained", "-D", "yanked",
                "advisories", "sources"])
    result = subprocess.run(cmd, cwd=Path(__file__).resolve().parents[1],
                            capture_output=True, encoding="utf-8")
    if result.returncode:
        print(result.stderr, file=sys.stderr)
        return result.returncode
    # cargo-deny's machine-readable RustSec report also includes transitive
    # unsoundness notices that may be absent from human-readable diagnostics.
    return 0 if check_report(json.loads(result.stdout)) else 1


if __name__ == "__main__":
    sys.exit(main())
