"""Collects the licences of all Rust packages inside the two apps. Run it after changing Cargo.lock;
the release workflow checks that nobody forgot."""

import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAMES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "OFL", "UFL")
APPS = [
    ("x86_64-pc-windows-msvc", ["phonecam-desktop", "phonecam-vcam"], "installer/LICENSE-third-party.txt", ""),
    ("aarch64-linux-android", ["phonecam-core"], "android/app/src/main/assets/LICENSE-third-party.txt",
     "ZXing core 3.5.3: Copyright ZXing authors, Apache License 2.0, https://github.com/zxing/zxing\n"),
]

for target, apps, out, extra in APPS:
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target]
    data = json.loads(subprocess.run(command, cwd=ROOT, check=True, capture_output=True, encoding="utf-8").stdout)
    packages = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    todo, used = [i for i, p in packages.items() if p["name"] in apps], set()
    while todo:
        if (i := todo.pop()) in used:
            continue
        used.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    head, texts = [], {}
    for p in sorted((packages[i] for i in used if packages[i]["source"]), key=lambda p: (p["name"], p["version"])):
        name = f"{p['name']} {p['version']}"
        head.append(f"{name}: {p['license'] or 'see below'}, {p['repository'] or 'crates.io'}")
        for file in sorted(Path(p["manifest_path"]).parent.rglob("*"), key=lambda f: f.as_posix()):
            if file.is_file() and file.name.upper().startswith(NAMES) and file.suffix.lower() in ("", ".txt", ".md") or \
               file.is_file() and file.name.upper().startswith("LICENSE-"):
                text = "\n".join(line.rstrip() for line in file.read_text("utf-8", "replace").splitlines()).strip()
                texts.setdefault(text, []).append(name)
    body = "\n\n".join(f"{'=' * 80}\n{', '.join(dict.fromkeys(n))}\n{'=' * 80}\n\n{t}" for t, n in texts.items())
    title = "PhoneCam contains these packages:\n\n"
    (ROOT / out).write_text(title + "\n".join(head) + f"\n{extra}\n{body}\n", "utf-8", newline="\n")
    print(out, len(head), "packages,", len(texts), "texts")
