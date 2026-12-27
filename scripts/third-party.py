#!/usr/bin/env python3
"""Writes THIRD_PARTY_LICENSES.md: the license of everything inside the released programs.

Run it after changing dependencies: python3 scripts/third-party.py
"""
import collections, json, pathlib, re, subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
PROGRAMS = {"cursor-app", "cursor-mcp"}
TARGETS = [
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
]
MIT = """MIT License

Copyright (c) {}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def shipped():
    """Every package that ends up in a program, on any system."""
    found = {}
    for target in TARGETS:
        command = ["cargo", "metadata", "--format-version", "1", "--locked"]
        out = subprocess.check_output([*command, "--filter-platform", target], cwd=ROOT)
        data = json.loads(out)
        packages = {p["id"]: p for p in data["packages"]}
        nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
        todo = [i for i in data["workspace_members"] if packages[i]["name"] in PROGRAMS]
        seen = set()
        while todo:
            i = todo.pop()
            if i in seen:
                continue
            seen.add(i)
            for d in nodes[i]["deps"]:
                if any(k["kind"] is None for k in d["dep_kinds"]):
                    todo.append(d["pkg"])
        found |= {i: packages[i] for i in seen if packages[i]["source"]}
    return sorted(found.values(), key=lambda p: (p["name"], p["version"]))


def apache(packages):
    """The standard text, from a component that has it."""
    for p in packages:
        file = pathlib.Path(p["manifest_path"]).parent / "LICENSE-APACHE"
        if file.is_file() and "END OF TERMS" in (text := file.read_text()):
            return text.split("END OF TERMS AND CONDITIONS")[0].strip()
    raise SystemExit("No component has the text of the Apache license")


def texts(package, apache_text):
    folder = pathlib.Path(package["manifest_path"]).parent
    terms = package["license"] or ""
    names = re.compile("LICEN[SC]E|COPYING|NOTICE|UNLICENSE", re.I)
    files = sorted(f for f in folder.iterdir() if f.is_file() and names.search(f.name))
    # Fonts come with theirs beside them.
    fonts = sorted((folder / "fonts").glob("*.txt"))
    choice = " OR " in terms or "/" in terms
    if choice and "MIT" in terms and (mit := [f for f in files if "MIT" in f.name.upper()]):
        # Take the simplest of the licenses on offer, and what is asked besides it.
        files = mit + [f for f in files if "UNICODE" in f.name.upper()]
    found = [f.read_text(errors="replace").strip() for f in files + fonts]
    if not files:
        if "MIT" in terms:
            authors = [re.sub(r"\s*<.*?>", "", a) for a in package["authors"]]
            found.append(MIT.format(", ".join(authors) or f"the {package['name']} authors"))
        elif terms == "Apache-2.0":
            found.append(apache_text)
        elif "BSL-1.0" in terms:
            found.append("Boost Software License 1.0: https://www.boost.org/LICENSE_1_0.txt")
        elif "CC0-1.0" in terms:
            found.append("Public domain: https://creativecommons.org/publicdomain/zero/1.0/")
        else:
            raise SystemExit(f"{package['name']} has no license text: {terms}")
    return found


def main():
    packages = shipped()
    apache_text = apache(packages)
    groups = collections.OrderedDict()
    for p in packages:
        for text in texts(p, apache_text):
            key = re.sub(r"\s+", " ", text)
            groups.setdefault(key, (text, []))[1].append(f"{p['name']} {p['version']}")
    icons = MIT.format("2020 Phosphor Icons")
    groups[icons] = (icons, ["Phosphor Icons, the symbols on the buttons"])
    out = [
        "# Third-party licenses",
        "",
        "Beadpoint contains the components below. Their licenses apply to them, not the",
        "[license of Beadpoint](LICENSE). Where a component offers a choice, the MIT license",
        "is used. The Rust standard library is also included, under the MIT license.",
        "",
        "Written by `scripts/third-party.py`. Don't edit it by hand.",
        "",
        "| Component | License |",
        "|---|---|",
    ]
    for p in packages:
        url = p["repository"] or f"https://crates.io/crates/{p['name']}"
        out.append(f"| [{p['name']} {p['version']}]({url}) | {p['license']} |")
    out += [
        "",
        "The source of the components under MPL-2.0 is unchanged, and at the links above.",
        "",
        "## License texts",
    ]
    for text, users in groups.values():
        out += ["", "---", "", "For " + ", ".join(dict.fromkeys(users)) + ":", "", "~~~text"]
        out += [text.replace("\r\n", "\n"), "~~~"]
    (ROOT / "THIRD_PARTY_LICENSES.md").write_text("\n".join(out) + "\n")
    print(f"{len(packages)} components, {len(groups)} texts")


main()
