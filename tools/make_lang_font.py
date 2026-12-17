#!/usr/bin/env python3
"""Builds the fallback fonts for the languages whose script the interface fonts lack.

The game embeds Archivo and IBM Plex Mono (Latin). Japanese needs a CJK font, which is far too big
to ship whole, so this script cuts Noto Sans CJK down to the characters the language files
(`crates/game/assets/lang/*.ron`) really use, plus the kana and common punctuation, and writes

    crates/game/assets/fonts/lang-regular.otf   (body text)
    crates/game/assets/fonts/lang-bold.otf      (headings, buttons, titles)

Run it after adding text to a language file (a missing glyph shows as an empty box), or when
adding a language with a new script — then give the source font of that script in SOURCES.

    python3 tools/make_lang_font.py [--regular FILE.ttc] [--bold FILE.ttc]

Needs `fonttools` (pip install fonttools). Noto Sans CJK: SIL Open Font License 1.1, see
crates/game/assets/fonts/CREDITS.md. Subsetting a font under the OFL is allowed; the licence text
stays next to it.
"""
import argparse
import re
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTCollection, TTFont

ROOT = Path(__file__).resolve().parent.parent
LANG_DIR = ROOT / "crates/game/assets/lang"
OUT_DIR = ROOT / "crates/game/assets/fonts"
NOTO = Path("/usr/share/fonts/noto-cjk")
# The Japanese cut of the (pan-CJK) Noto Sans CJK collection: font number 0 is "JP".
SOURCES = {"regular": NOTO / "NotoSansCJK-Regular.ttc", "bold": NOTO / "NotoSansCJK-Bold.ttc"}

# Always included: hiragana, katakana, CJK punctuation, full-width forms, arrows and the like,
# so that a translator's next text does not need a rebuild for the common characters.
ALWAYS = (
    list(range(0x3000, 0x3100))   # punctuation, hiragana, katakana
    + list(range(0x31F0, 0x3200))  # katakana extensions
    + list(range(0xFF01, 0xFF5F))  # full-width ASCII
    + [0x2192, 0x2190, 0x2212, 0x00D7, 0x2026, 0x00B7, 0x25B8, 0x2022]
)


def used_characters():
    chars = set(ALWAYS)
    for f in sorted(LANG_DIR.glob("*.ron")):
        chars.update(ord(c) for c in f.read_text() if ord(c) > 0x7F)
    return chars


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--regular", default=SOURCES["regular"])
    ap.add_argument("--bold", default=SOURCES["bold"])
    ap.add_argument("--check", action="store_true", help="only report characters the built fonts lack")
    args = ap.parse_args()
    chars = used_characters()
    if args.check:
        source = TTCollection(args.regular).fonts[0].getBestCmap()
        for name in ("regular", "bold"):
            cmap = TTFont(OUT_DIR / f"lang-{name}.otf").getBestCmap()
            missing = sorted(c for c in chars if c in source and c not in cmap)
            print(f"lang-{name}.otf: {len(missing)} characters missing", "".join(map(chr, missing)))
        return
    lacking = sorted(c for c in chars if c not in TTCollection(args.regular).fonts[0].getBestCmap() and c > 0x3000)
    print(f"{len(chars)} characters", f"(the source font lacks: {''.join(map(chr, lacking))})" if lacking else "")
    for name, src in (("regular", args.regular), ("bold", args.bold)):
        font = TTCollection(src).fonts[0]
        opts = subset.Options()
        opts.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]  # keep the licence texts
        opts.notdef_outline = True
        opts.hinting = False
        sub = subset.Subsetter(opts)
        sub.populate(unicodes=sorted(chars))
        sub.subset(font)
        out = OUT_DIR / f"lang-{name}.otf"
        font.flavor = None
        font.save(out)
        print(f"{out.relative_to(ROOT)}: {out.stat().st_size // 1024} KiB")


main()
