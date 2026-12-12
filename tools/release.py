#!/usr/bin/env python3
"""Stages the five drop-in files for a release and, with a tag, zips them as the launcher expects.

    python tools/release.py            # build + stage into dist/staging
    python tools/release.py v0.1.0     # also make 2026Patch-v0.1.0-x64.zip

The DLL is built as rektroom_patch.dll and shipped as 2026patch.dll (the name the game and the
launcher look for). Never add a private RSA key to the shipped INI; VoiceKeyXml stays blank here and
the launcher fills in RektRoom's public key.
"""
import pathlib
import shutil
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILES = ["2026patch.dll", "Injector.exe", "2026patch.ini", "RecRoomScreen.bat", "RecRoomVR.bat"]


def assert_no_private_key(ini: str) -> None:
    # The shipped INI must never carry private RSA fields.
    import re
    if re.search(r"<(?:D|P|Q|DP|DQ|InverseQ)(?:\s|>)", ini):
        raise SystemExit("Refusing to package: the INI contains private RSA key fields.")


def main() -> None:
    tag = sys.argv[1] if len(sys.argv) > 1 else None
    subprocess.run(["cargo", "build", "--release", "-p", "patch-dll", "-p", "injector"], cwd=ROOT, check=True)
    release = ROOT / "target" / "release"
    staging = ROOT / "dist" / "staging"
    staging.mkdir(parents=True, exist_ok=True)
    assert_no_private_key((ROOT / "dist" / "2026patch.ini").read_text(encoding="utf-8"))
    shutil.copy2(release / "rektroom_patch.dll", staging / "2026patch.dll")
    shutil.copy2(release / "Injector.exe", staging / "Injector.exe")
    for name in ["2026patch.ini", "RecRoomScreen.bat", "RecRoomVR.bat"]:
        shutil.copy2(ROOT / "dist" / name, staging / name)
    print(f"Staged {len(FILES)} files in {staging}")
    if tag:
        archive = ROOT / f"2026Patch-{tag}-x64.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zip:
            for name in FILES:
                zip.write(staging / name, name)
        print(f"Wrote {archive}")


if __name__ == "__main__":
    main()
