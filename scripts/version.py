"""The version of the next release, written into both crates: python3 scripts/version.py [X.Y.Z]

Without an argument it is the version in Cargo.toml or, if that one is released already (it has a
tag), the next patch version after the newest release. Prints the version.
"""
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
FORM = re.compile(r"(\d+)\.(\d+)\.(\d+)")


def released():
    tags = subprocess.run(["git", "tag", "--list", "v*"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.split()
    found = (FORM.fullmatch(tag[1:]) for tag in tags)
    return {tuple(map(int, one.groups())) for one in found if one}


def choose(wanted, written, done):
    asked = FORM.fullmatch(wanted or written)
    if not asked:
        sys.exit(f"{wanted or written} is not a version like 1.2.3")
    version = tuple(map(int, asked.groups()))
    if done and version <= max(done):
        if wanted:
            sys.exit(f"{wanted} is not newer than the newest release, {'.'.join(map(str, max(done)))}")
        major, minor, patch = max(done)
        version = (major, minor, patch + 1)
    return ".".join(map(str, version))


def write(version):
    for folder, name in ((ROOT, "kovan"), (ROOT / "voice", "kovan-voice")):
        for file, before in (("Cargo.toml", f'name = "{name}"\n'), ("Cargo.lock", f'name = "{name}"\n')):
            text = (folder / file).read_text(encoding="utf-8")
            fresh, count = re.subn(re.escape(before) + r'version = "[^"]*"', f'{before}version = "{version}"', text)
            if count != 1:
                sys.exit(f"the version was not found in {folder / file}")
            (folder / file).write_text(fresh, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    written = re.search(r'^version = "([^"]*)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    version = choose(sys.argv[1].strip().removeprefix("v") if len(sys.argv) > 1 else "", written, released())
    write(version)
    print(version)
