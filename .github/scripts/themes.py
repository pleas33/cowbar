"""Theme gallery tooling.

  python themes.py accept   adds the theme in a GitHub issue (env BODY, SUBMITTER) to themes/
  python themes.py build    validates themes/ and writes the gallery site to _site/

Submissions are untrusted: every file is parsed and re-written from its validated values, never
copied as-is, and file names come from a slug of the theme name.
"""
import json
import os
import re
import shutil
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
THEMES = ROOT / "themes"
SITE_SRC = ROOT / "site"
OUT = ROOT / "_site"

FIELDS = [
    ("base", "bar background"),
    ("surface0", "pill background"),
    ("surface1", "borders"),
    ("text", "text"),
    ("subtext", "dim text"),
    ("accent", "launcher, selection"),
    ("pink", "clock"),
    ("red", "errors, close"),
    ("yellow", "RAM"),
    ("green", "CPU"),
    ("teal", "volume"),
    ("lavender", "extra"),
]
# Newer slots a theme may leave out (cowbar works them out from the others).
OPTIONAL = [
    ("attention", "apps wanting attention"),
    ("icons", "app icons (themed icons)"),
]
HEX = re.compile(r"^#?[0-9a-fA-F]{6}$")
STOCK = {"catppuccin-mocha", "catppuccin-latte", "gruvbox", "nord", "tokyo-night"}


class Bad(Exception):
    pass


def clean_text(s, what):
    if not isinstance(s, str):
        raise Bad(f"{what} must be text")
    s = s.strip()
    if any(ord(c) < 32 or ord(c) == 127 for c in s):
        raise Bad(f"{what} has control characters in it")
    if len(s) > 40:
        raise Bad(f"{what} is longer than 40 characters")
    return s


def parse(text):
    """Theme text -> {name, author, colors}. Gallery themes must spell out all 12 colors."""
    if len(text) > 64 * 1024:
        raise Bad("that is too big to be a theme")
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise Bad(f"not a valid theme file: {e}")
    extra = set(data) - {"name", "author", "based_on", "colors"}
    if extra:
        raise Bad(f"unknown keys: {', '.join(sorted(extra))}")
    name = clean_text(data.get("name", ""), "name")
    if not name:
        raise Bad("the theme has no name")
    author = clean_text(data.get("author", ""), "author")
    colors = data.get("colors", {})
    if not isinstance(colors, dict):
        raise Bad("[colors] must be a table")
    unknown = set(colors) - {f for f, _ in FIELDS + OPTIONAL}
    if unknown:
        raise Bad(f"not color slots: {', '.join(sorted(unknown))}")
    out = {}
    for f, _ in FIELDS:
        v = colors.get(f)
        if v is None:
            raise Bad(f"colors.{f} is missing (gallery themes list all 12 colors)")
        if not isinstance(v, str) or not HEX.match(v.strip()):
            raise Bad(f"colors.{f} is not a #rrggbb color")
        out[f] = "#" + v.strip().lstrip("#").lower()
    for f, _ in OPTIONAL:
        v = colors.get(f)
        if v is None:
            continue
        if not isinstance(v, str) or not HEX.match(v.strip()):
            raise Bad(f"colors.{f} is not a #rrggbb color")
        out[f] = "#" + v.strip().lstrip("#").lower()
    return {"name": name, "author": author, "colors": out}


def render(t, shared_by=None):
    """The same layout cowbar itself writes."""
    q = lambda s: s.replace("\\", "\\\\").replace('"', '\\"')
    lines = ["# cowbar theme. Double-click this file to install it, or drop it on the bar."]
    if shared_by:
        lines.append(f"# shared by @{shared_by}")
    lines.append(f'name = "{q(t["name"])}"')
    if t["author"]:
        lines.append(f'author = "{q(t["author"])}"')
    lines += ["", "[colors]"]
    for f, what in FIELDS:
        lines.append(f'{f:<9}= "{t["colors"][f]}"   # {what}')
    for f, what in OPTIONAL:
        if f in t["colors"]:
            lines.append(f'{f:<9}= "{t["colors"][f]}"   # {what}')
    return "\n".join(lines) + "\n"


def slug(name):
    out = ""
    for ch in name.strip().lower():
        if ch.isascii() and ch.isalnum():
            out += ch
        elif out and not out.endswith("-"):
            out += "-"
    out = out[:40].strip("-")
    return out or "theme"


def extract(body):
    """The theme from an issue-form body: the ```toml block, else the whole body."""
    m = re.search(r"```(?:toml)?\s*\n(.*?)```", body or "", re.S)
    return m.group(1) if m else (body or "")


def output(key, value):
    path = os.environ.get("GITHUB_OUTPUT")
    if path:
        with open(path, "a", encoding="utf-8") as f:
            f.write(f"{key}={value}\n")


def accept():
    submitter = re.sub(r"[^A-Za-z0-9-]", "", os.environ.get("SUBMITTER", ""))[:39]
    try:
        t = parse(extract(os.environ.get("BODY", "")))
    except Bad as e:
        output("error", str(e).replace("\n", " "))
        print(f"rejected: {e}", file=sys.stderr)
        sys.exit(1)
    base = slug(t["name"])
    tid, n = base, 2
    while tid in STOCK or (THEMES / f"{tid}.cowtheme").exists():
        tid, n = f"{base}-{n}", n + 1
    THEMES.mkdir(exist_ok=True)
    (THEMES / f"{tid}.cowtheme").write_text(render(t, submitter or None), encoding="utf-8")
    output("id", tid)
    print(f"added themes/{tid}.cowtheme")


def last_change(p):
    """When the theme file was last committed (Unix time), 0 if git doesn't know."""
    import subprocess

    try:
        out = subprocess.run(
            ["git", "log", "-1", "--format=%ct", "--", str(p)],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        return int(out) if out else 0
    except (OSError, subprocess.CalledProcessError, ValueError):
        return 0


def build():
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "t").mkdir(parents=True)
    index, failed = [], []
    for p in sorted(THEMES.glob("*.cowtheme")):
        text = p.read_text(encoding="utf-8")
        try:
            t = parse(text)
        except Bad as e:
            failed.append(f"{p.name}: {e}")
            continue
        m = re.search(r"^# shared by @([A-Za-z0-9-]+)$", text, re.M)
        tid = p.stem
        shutil.copy(p, OUT / "t" / p.name)
        index.append(
            {
                "id": tid,
                "name": t["name"],
                "author": t["author"],
                "shared_by": m.group(1) if m else None,
                "stock": tid in STOCK,
                "colors": t["colors"],
                "file": f"t/{p.name}",
                "updated": last_change(p),
            }
        )
    # Newest (most recently added or edited) first.
    index.sort(key=lambda e: (-e["updated"], e["name"].lower()))
    if failed:
        print("broken theme files:\n  " + "\n  ".join(failed), file=sys.stderr)
        sys.exit(1)
    (OUT / "themes.json").write_text(json.dumps(index, indent=1), encoding="utf-8")
    for f in SITE_SRC.iterdir():
        if f.is_file():
            shutil.copy(f, OUT / f.name)
    print(f"built gallery with {len(index)} themes")


if __name__ == "__main__":
    {"accept": accept, "build": build}[sys.argv[1]]()
