#!/usr/bin/env python3
"""Lists the texts of the game that a language file does not translate yet.

    python3 tools/i18n_missing.py ja          # every text without a translation
    python3 tools/i18n_missing.py ja --stale  # keys of the file that no source uses any more

Texts are string literals of the interface sources (`crates/game/src`, the `label()` /
`describe()` functions of `cc_core`, `cc_sim` messages) and the `name` / `description` rows of
`data/*.ron`. It is a heuristic (a literal that is not shown does appear in the list), the
runtime check is `CC_I18N_MISSING=1 cargo run`, which prints what the screens really asked for.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCES = [
    "crates/game/src/ui", "crates/game/src/game", "crates/game/src/net.rs",
    "crates/cc_core/src/settings.rs", "crates/cc_core/src/content.rs", "crates/cc_core/src/lib.rs",
    "crates/cc_core/src/research.rs", "crates/cc_core/src/system.rs", "crates/cc_sim/src/lib.rs",
    "crates/game/src/settings.rs",
]
LITERAL = re.compile(r'"((?:[^"\\]|\\.)*)"')
FIELD = re.compile(r'^\s*(?:name|description):\s*"((?:[^"\\]|\\.)*)"', re.M)


def unescape(s):
    return s.replace('\\"', '"').replace("\\n", "\n").replace("\\\\", "\\")


def looks_like_text(s):
    if not re.search(r"[A-Za-z]{3}", s) or s.startswith(("http", "assets/", "CC_")):
        return False
    if re.fullmatch(r"[a-z0-9_.:/#{}\-\[\]]+", s) and " " not in s:
        return False  # ids, paths, format specs
    return not s.startswith(("{", "<", "//", "\\u"))


def candidates():
    found = {}
    for src in SOURCES:
        path = ROOT / src
        files = sorted(path.rglob("*.rs")) if path.is_dir() else [path]
        for f in files:
            in_tests = False
            for n, line in enumerate(f.read_text().splitlines(), 1):
                if "#[cfg(test)]" in line:
                    in_tests = True
                if in_tests or line.strip().startswith(("//", "assert", "#[", "eprintln", "println", "panic", "expect")):
                    continue
                if re.search(r"env::var|from_id_salt|Id::new|\.id\(|Area::new|LayerId|Window::new\(\"|\.expect\(|include_", line):
                    continue
                for m in LITERAL.finditer(line):
                    s = unescape(m.group(1))
                    if looks_like_text(s):
                        found.setdefault(s, f"{f.relative_to(ROOT)}:{n}")
    for f in sorted((ROOT / "data").glob("*.ron")):
        for m in FIELD.finditer(f.read_text()):
            found.setdefault(unescape(m.group(1)), str(f.relative_to(ROOT)))
    return found


def keys_of(lang):
    text = (ROOT / f"crates/game/assets/lang/{lang}.ron").read_text()
    return {unescape(m.group(1)) for m in re.finditer(r'^\s*"((?:[^"\\]|\\.)*)"\s*:', text, re.M)}


def main():
    lang = sys.argv[1] if len(sys.argv) > 1 else "ja"
    have = keys_of(lang)
    found = candidates()
    if "--stale" in sys.argv:
        for k in sorted(have - set(found)):
            print(repr(k))
        return
    for k, where in found.items():
        if k not in have:
            print(f"{where}\t{k!r}")


main()
