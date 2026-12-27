#!/usr/bin/env python3
"""Materialise binary assets transported as base64 text.

The fork's snapshot push to GitHub is UTF-8 only, so these binaries travel as
`<path>.b64` siblings and are decoded here before packaging/checks. Idempotent:
a file already present with the pinned sha256 is left untouched (local builds).
Font hashes are the ones recorded in THIRD-PARTY-NOTICES.md.
"""
import base64
import hashlib
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

ASSETS = {
    "pkg/subfont-bevietnampro-bold.ttf":
        "7f738fe5c43c8872807b20e2d30d42163618de8a4daf7f48a939adac32c16847",
    "pkg/subfont-roboto-bold.ttf":
        "07ee011e62fd0dd0639f730fe20f6a49e325ecc1110134fadfb0062acdee3772",
    "pkg/subfont-montserrat-bold.ttf":
        "bc6e854971cea46b463be6f9eef4d9cd52f51cfc1fc0dd90c9d3e6483dc0ec61",
    "pkg/subfont-nunito-bold.ttf":
        "acf2feedcbad94f31f7cf8a2010a79e3074a0f6f576dbcf14718beba29b574bd",
    "rust-modules/appkit/src/hud_format/fixtures/classic.plxhud":
        "32bf68e3a389a72ac96ad02ab6ad39feb5fcfd991a33f47f79067cd442d857b9",
    "site/hud/examples/classic.plxhud":
        "32bf68e3a389a72ac96ad02ab6ad39feb5fcfd991a33f47f79067cd442d857b9",
}


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def main():
    for rel, want in ASSETS.items():
        path = os.path.join(ROOT, rel)
        if os.path.exists(path):
            with open(path, "rb") as fh:
                if sha256(fh.read()) == want:
                    continue
        with open(path + ".b64", "rb") as fh:
            data = base64.b64decode(fh.read())
        got = sha256(data)
        if got != want:
            sys.exit(f"decode-b64-assets: {rel} sha256 {got} != pinned {want}")
        tmp = path + ".tmp"
        with open(tmp, "wb") as fh:
            fh.write(data)
        os.replace(tmp, path)
        print(f"decode-b64-assets: materialised {rel} ({len(data)} bytes)")


if __name__ == "__main__":
    main()
