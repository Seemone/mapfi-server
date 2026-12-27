"""Print the licence texts of every crate linked into the released program.

Usage: python3 scripts/third_party_licenses.py <target-triple> [<target-triple> ...]
The crate sources must be available (run `cargo fetch --locked` first).
"""

import json
import pathlib
import subprocess
import sys

NAMES = ("license", "licence", "copying", "notice", "unlicense")


def linked_packages(target):
    """Packages reachable from the program through normal dependencies."""
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target]
        )
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    root = metadata["resolve"]["root"]
    seen, queue = {root}, [root]
    while queue:
        for dep in nodes[queue.pop()]["deps"]:
            normal = any(kind["kind"] is None for kind in dep["dep_kinds"])
            if normal and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                queue.append(dep["pkg"])
    return [packages[identity] for identity in seen if identity != root]


def main(targets):
    crates = {}
    for target in targets:
        for package in linked_packages(target):
            crates[(package["name"], package["version"])] = package
    out = [
        "Third-party software in mapfi-server",
        "",
        "The program also contains the Rust standard library (MIT OR Apache-2.0,",
        "https://github.com/rust-lang/rust) and, on Linux, the musl C library (MIT,",
        "https://musl.libc.org).",
    ]
    for (name, version), package in sorted(crates.items()):
        out += ["", "=" * 72, f"{name} {version}", f"Licence: {package['license']}"]
        if package["repository"]:
            out.append(package["repository"])
        folder = pathlib.Path(package["manifest_path"]).parent
        for path in sorted(folder.iterdir()):
            if path.is_file() and path.name.lower().startswith(NAMES):
                text = path.read_text(encoding="utf-8", errors="replace").strip()
                out += ["", f"--- {path.name}", "", text]
    sys.stdout.buffer.write(("\n".join(out) + "\n").encode("utf-8"))


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    main(sys.argv[1:])
