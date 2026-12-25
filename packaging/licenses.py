#!/usr/bin/env python3
# collects the license texts of every rust library inside the programs, licenses.py TARGET
import json, pathlib, subprocess, sys

root = pathlib.Path(__file__).resolve().parent.parent
target = sys.argv[1]


def cargo(*args):
    return subprocess.run(["cargo", *args, "--locked"], cwd=root, check=True, stdout=subprocess.PIPE, text=True).stdout


tree = cargo("tree", "--workspace", "--target", target, "-e", "normal", "--prefix", "none", "-f", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
packages = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target))["packages"]
texts = {}
for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    folder = pathlib.Path(p["manifest_path"]).parent
    # our own crates bring their license files along
    if (p["name"], "v" + p["version"]) not in used or p["name"].startswith("orang-"):
        continue
    # not every library ships its text, so the license name and source come first
    print(p["name"], p["version"], p["license"] or "", p["repository"] or "", sep="  ")
    files = [f for f in folder.rglob("*") if f.is_file() and f.suffix.lower() in ("", ".txt", ".md") and "target" not in f.parts
             and (f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")) or f.parent.name == "fonts")]
    for f in files:
        texts.setdefault(f.read_text(errors="replace").strip(), []).append(p["name"])
for text, names in texts.items():
    print("\n" + "=" * 80 + "\n" + ", ".join(dict.fromkeys(names)) + "\n\n" + text)
