"""The version of Kovan. It stands in both crates, and a new one on main is released by itself.

python3 scripts/version.py         checks it, and prints version=X.Y.Z and new=true, or new=false if it is released
python3 scripts/version.py X.Y.Z   writes it
"""
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
FORM = re.compile(r"(\d+)\.(\d+)\.(\d+)")
PLACES = [
    (ROOT / folder / file, re.compile(rf'(?<=^name = "{name}"\nversion = ")[^"]*', re.M))
    for folder, name in ((".", "kovan"), ("voice", "kovan-voice"))
    for file in ("Cargo.toml", "Cargo.lock")
]


def parts(version):
    found = FORM.fullmatch(version)
    if not found:
        sys.exit(f"{version} is not a version like 1.2.3")
    return tuple(map(int, found.groups()))


def is_new(version, released):
    """Whether the version is still to be released; one older than the newest release is an error."""
    if version in released:
        return False
    newest = max(released, key=parts, default=None)
    if newest and parts(version) < parts(newest):
        sys.exit(f"{version} is older than the newest release, {newest}")
    return True


def released():
    tags = subprocess.run(["git", "tag", "--list", "v*"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.split()
    return [tag[1:] for tag in tags if FORM.fullmatch(tag[1:])]


def read():
    found = {str(file.relative_to(ROOT)): place.findall(file.read_text(encoding="utf-8")) for file, place in PLACES}
    versions = {tuple(one) for one in found.values()}
    if len(versions) != 1 or len(next(iter(versions))) != 1:
        sys.exit(f"the files do not have one and the same version: {found}\nwrite it with: python3 scripts/version.py X.Y.Z")
    return versions.pop()[0]


def write(version):
    for file, place in PLACES:
        fresh, count = place.subn(version, file.read_text(encoding="utf-8"))
        if count != 1:
            sys.exit(f"the version was not found in {file}")
        file.write_text(fresh, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    if len(sys.argv) > 1:
        wanted = sys.argv[1].removeprefix("v")
        parts(wanted)
        write(wanted)
    else:
        version = read()
        parts(version)
        print(f"version={version}\nnew={str(is_new(version, released())).lower()}")
