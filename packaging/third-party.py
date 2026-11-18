#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: every crate compiled into RustOra's programs (the desktop app on Linux and
Windows, the web build and its server), with its licence and the licence / notice files it ships (MIT, Apache and
BSD ask for them to go along with binaries; egui's built-in fonts come with their font licences).
Needs only cargo. Run: python3 packaging/third-party.py"""
import json
import os
import subprocess

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
OUT = os.path.join(ROOT, "THIRD-PARTY-LICENSES.txt")
# the programs that are distributed, and the platforms they are built for
ROOTS = ["ui", "server"]
TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu", "i686-pc-windows-gnu", "wasm32-unknown-unknown"]
# file names (lower case) taken as licence or notice texts, in a crate's directory or one level below
NAMES = ("license", "licence", "copying", "notice", "copyright", "ofl", "ufl")


def linked(target):
    """Package ids compiled into the roots' binaries for one target (normal dependencies, not build or dev ones)."""
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--filter-platform", target], cwd=ROOT))
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    names = {p["id"]: p["name"] for p in meta["packages"]}
    todo = [i for i in nodes if names[i] in ROOTS and i in meta["workspace_members"]]
    seen = set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]):
                todo.append(d["pkg"])
    return seen, meta


def texts(manifest):
    """The licence and notice files of a crate, by their path in it."""
    base = os.path.dirname(manifest)
    found = []
    for top, dirs, files in os.walk(base):
        rel = os.path.relpath(top, base)
        if rel != ".":
            dirs[:] = []  # one level below the crate's directory
        else:
            dirs[:] = [d for d in dirs if d not in ("src", "tests", "target", "examples", "benches", "docs", ".git")]
        for f in sorted(files):
            if f.lower().startswith(NAMES) or f.lower().endswith(".license"):
                found.append(os.path.join(top, f))
    return sorted(found)


def main():
    packages = {}
    for t in TARGETS:
        ids, meta = linked(t)
        members = set(meta["workspace_members"])
        for p in meta["packages"]:
            if p["id"] in ids and p["id"] not in members:
                packages[(p["name"], p["version"])] = p
    out = ["Third-party software in RustOra",
           "",
           "RustOra (MIT OR Apache-2.0) is built from the crates below; each keeps its own licence. Where a crate offers",
           "a choice of licences, RustOra uses it under the permissive one (MIT, Apache-2.0 or similar).",
           "Oracle Instant Client is not part of these programs: it is installed separately (or, in the AppImage, bundled",
           "under Oracle's own licence, which is included there).",
           ""]
    out += [f"  {n} {v}  ({p.get('license') or 'see its licence files'})" for (n, v), p in sorted(packages.items())]
    shown = {}
    for (n, v), p in sorted(packages.items()):
        out += ["", "=" * 100, f"{n} {v}", f"License: {p.get('license') or 'see below'}",
                *([f"Repository: {p['repository']}"] if p.get("repository") else []), "=" * 100]
        files = texts(p["manifest_path"])
        if not files:
            out += ["", "(the crate ships no licence file; its licence is named above)"]
        for f in files:
            with open(f, encoding="utf-8", errors="replace") as fh:
                text = fh.read().rstrip()
            name = os.path.relpath(f, os.path.dirname(p['manifest_path']))
            # a text met before (the Apache licence, mostly) is printed once
            key = " ".join(text.split())
            if key in shown:
                out += ["", f"--- {name}: the same text as {shown[key]} ---"]
            else:
                shown[key] = f"{n} {v} ({name})"
                out += ["", f"--- {name} ---", "", text]
    with open(OUT, "w", encoding="utf-8") as fh:
        fh.write("\n".join(out) + "\n")
    print(f"Wrote {os.path.relpath(OUT, ROOT)}: {len(packages)} crates")


if __name__ == "__main__":
    main()
