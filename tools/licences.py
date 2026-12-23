"""Prints the licences of everything that is built into the app:

    python3 tools/licences.py aarch64-apple-darwin x86_64-apple-darwin

Needs the packages to be downloaded, as they are after a build.
"""

import json
import subprocess
import sys
from pathlib import Path

NAMES = ("LICEN", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT")
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN
AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def packages(target):
    """Everything the app itself uses on this system, without tests and build tools."""
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target]
    data = json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout)
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    root = data["resolve"]["root"]
    used, waiting = set(), [root]
    while waiting:
        package = waiting.pop()
        if package not in used:
            used.add(package)
            links = nodes[package]["deps"]
            waiting += [d["pkg"] for d in links if any(k["kind"] is None for k in d["dep_kinds"])]
    return {p["id"]: p for p in data["packages"] if p["id"] in used - {root}}


def texts(package):
    folder = Path(package["manifest_path"]).parent
    files = [f for f in folder.rglob("*") if f.is_file() and f.name.upper().startswith(NAMES)]
    # Some packages contain a library in C with its own. Where that offers two, the app
    # uses the first. The GPL only covers tools that are not in the app.
    files = [
        f
        for f in files
        if f.suffix != ".rs"
        and "tests" not in f.relative_to(folder).parts
        and "GPL" not in f.name
        and not (f.name == "COPYING" and (f.parent / "LICENSE").exists())
    ]
    # The fonts that come with egui have their own.
    files += (folder / "fonts").glob("*.txt")
    for file in sorted(files):
        text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
        yield file.name, text


def main():
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    found = {}
    for target in sys.argv[1:]:
        found.update(packages(target))
    if not found:
        sys.exit(__doc__)
    line = "=" * 80
    print("Thermal Picker contains these packages. Their licences are below.")
    print("The digits it compares with photos were drawn with the font Roboto,")
    print("Copyright 2011 Google Inc., Apache License 2.0.\n")

    numbers, bare = {}, []
    for package in sorted(found.values(), key=lambda p: (p["name"], p["version"])):
        print(f"{package['name']} {package['version']}: {package['license']}")
        if package["repository"]:
            print(f"    {package['repository']}")
        own = [numbers.setdefault(text, len(numbers) + 1) for _, text in texts(package) if text]
        if own:
            print("    Texts:", ", ".join(map(str, own)))
        else:
            bare.append(package)
            authors = ", ".join(package["authors"]) or "its authors"
            print(f"    Copyright {authors}. The package has no text of its own: see the end.")
    for text, number in numbers.items():
        print(f"\n{line}\nText {number}\n{line}\n\n{text}")
    print(f"\n{line}\nPackages without a text of their own\n{line}\n")
    print("Those that offer the MIT License are used under it:\n")
    print(MIT)
    print("\nThe others are used under the licence named above, whose text is above or at")
    others = {p["license"] for p in bare if "MIT" not in p["license"]}
    for name in sorted(others):
        print(f"    https://spdx.org/licenses/{name}.html")


main()
