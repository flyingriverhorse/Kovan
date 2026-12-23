"""python3 scripts/test_version.py"""
import version

assert version.is_new("0.1.0", [])
assert version.is_new("0.10.0", ["0.9.0", "0.2.0"])  # by number, not by letter
assert not version.is_new("0.9.0", ["0.9.0", "0.10.0"])
for wrong in (lambda: version.is_new("0.9.1", ["0.10.0"]), lambda: version.parts("1.2"), lambda: version.parts("1.2.3-beta")):
    try:
        wrong()
    except SystemExit:
        continue
    raise AssertionError("a wrong version was accepted")
