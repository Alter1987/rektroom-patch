#!/usr/bin/env python3
"""Stages the five drop-in files for a release and, with a tag, zips them as the launcher expects.

    python tools/release.py            # build + stage into dist/staging
    python tools/release.py v0.1.0     # also make 2026Patch-v0.1.0-x64.zip

The DLL is built as rektroom_patch.dll and shipped as 2026patch.dll (the name the game and the
launcher look for).

RektRoom's Tachyon PUBLIC key goes into the shipped INI's VoiceKeyXml when TACHYON_PUBLIC_KEY (the
key's XML) or TACHYON_PUBLIC_KEY_FILE (a path to it) is set; the release workflow passes the
repository variable TACHYON_PUBLIC_KEY. Without one, VoiceKeyXml stays blank and the game keeps its
own key, which RektRoom's Tachyon can't read. Private RSA fields are refused either way.
"""
import os
import pathlib
import re
import shutil
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILES = ["2026patch.dll", "Injector.exe", "2026patch.ini", "RecRoomScreen.bat", "RecRoomVR.bat"]


def assert_no_private_key(ini: str) -> None:
    # The shipped INI must never carry private RSA fields.
    if re.search(r"<(?:D|P|Q|DP|DQ|InverseQ)(?:\s|>)", ini):
        raise SystemExit("Refusing to package: the INI contains private RSA key fields.")


PUBLIC_KEY = re.compile(r"<RSAKeyValue><Modulus>[A-Za-z0-9+/]+={0,2}</Modulus><Exponent>[A-Za-z0-9+/]+={0,2}</Exponent></RSAKeyValue>")


def tachyon_public_key() -> str:
    """RektRoom's Tachyon public key on one line, or "" when none is configured."""
    key = os.environ.get("TACHYON_PUBLIC_KEY", "")
    path = os.environ.get("TACHYON_PUBLIC_KEY_FILE", "")
    if path:
        key = pathlib.Path(path).read_text(encoding="utf-8")
    key = re.sub(r">\s+<", "><", key.strip())
    if not key:
        return ""
    assert_no_private_key(key)
    if not PUBLIC_KEY.fullmatch(key):
        raise SystemExit("TACHYON_PUBLIC_KEY must be an <RSAKeyValue> with only <Modulus> and <Exponent>.")
    return key


def with_voice_key(ini: str, key: str) -> str:
    lines = ini.split("\n")
    at = [i for i, l in enumerate(lines) if l.split("=", 1)[0].strip().lower() == "voicekeyxml"]
    if len(at) != 1:
        raise SystemExit("dist/2026patch.ini must have exactly one VoiceKeyXml line.")
    lines[at[0]] = "VoiceKeyXml=" + key + ("\r" if lines[at[0]].endswith("\r") else "")
    return "\n".join(lines)


def main() -> None:
    tag = sys.argv[1] if len(sys.argv) > 1 else None
    subprocess.run(["cargo", "build", "--release", "-p", "patch-dll", "-p", "injector"], cwd=ROOT, check=True)
    release = ROOT / "target" / "release"
    staging = ROOT / "dist" / "staging"
    staging.mkdir(parents=True, exist_ok=True)
    assert_no_private_key((ROOT / "dist" / "2026patch.ini").read_text(encoding="utf-8"))
    shutil.copy2(release / "rektroom_patch.dll", staging / "2026patch.dll")
    shutil.copy2(release / "Injector.exe", staging / "Injector.exe")
    for name in ["RecRoomScreen.bat", "RecRoomVR.bat"]:
        shutil.copy2(ROOT / "dist" / name, staging / name)
    key = tachyon_public_key()
    ini = with_voice_key((ROOT / "dist" / "2026patch.ini").read_bytes().decode("utf-8"), key)
    assert_no_private_key(ini)
    (staging / "2026patch.ini").write_bytes(ini.encode("utf-8"))
    print(f"Staged {len(FILES)} files in {staging}")
    print("VoiceKeyXml: RektRoom's Tachyon public key" if key else
          "WARNING: no TACHYON_PUBLIC_KEY set; VoiceKeyXml is blank, so the game keeps its own key")
    if tag:
        archive = ROOT / f"2026Patch-{tag}-x64.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zip:
            for name in FILES:
                zip.write(staging / name, name)
        print(f"Wrote {archive}")


if __name__ == "__main__":
    main()
