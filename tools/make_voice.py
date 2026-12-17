#!/usr/bin/env python3
"""Makes the voice clips of the assistant (ARIA) for a language.

    python3 tools/make_voice.py en            # one language
    python3 tools/make_voice.py               # every language of i18n::LANGUAGES
    python3 tools/make_voice.py ja --only attack    # only clips whose key starts with this

What it does: asks the game for every sentence (`cosmic-conflict --voice-lines <lang>`, the
text and how to say it, i.e. the `spoken` field of the language file), reads each with
espeak-ng, runs it through a "ship radio" filter with ffmpeg and writes
`crates/game/assets/audio/voice/<lang>/<key>.ogg` plus `index.txt` (`key<TAB>seconds`; the game
plays a clip only when its key is listed there).

Needs: espeak-ng, ffmpeg (with libvorbis) and a build of the game. Free software only — see
`crates/game/assets/audio/CREDITS.md`. espeak-ng is a formant synthesiser: clearly synthetic,
which suits a ship's computer. For a better voice replace the `speak` function (any program
that writes a WAV) and run the script again.
"""
import argparse
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/game/assets/audio/voice"

# language code -> espeak-ng voice (and the speed in words per minute, pitch 0-99)
VOICES = {
    "en": ("en-us+f3", 150, 55),
    "ja": ("ja+f3", 150, 55),
}

# Telephone band, light compression, a little grit: the voice comes over a comm channel.
RADIO = (
    "highpass=f=260,lowpass=f=4200,"
    "acompressor=threshold=0.08:ratio=4:attack=5:release=80:makeup=2,"
    "aecho=0.8:0.6:14:0.12,loudnorm=I=-17:TP=-2:LRA=6,"
    # A short pad of silence before and after.
    "adelay=120|120,apad=pad_dur=0.15"
)


def run(cmd, **kw):
    return subprocess.run(cmd, check=True, capture_output=True, **kw)


def languages():
    text = (ROOT / "crates/game/src/i18n.rs").read_text()
    return re.findall(r'code:\s*"([a-z]{2,3})"', text)


def voice_lines(lang):
    out = run(["cargo", "run", "-q", "-p", "cosmic-conflict", "--", "--voice-lines", lang], cwd=ROOT).stdout.decode()
    lines = []
    for row in out.splitlines():
        parts = row.split("\t")
        if len(parts) == 3:
            lines.append(tuple(parts))
    return lines


def speak(lang, text, wav):
    voice, speed, pitch = VOICES[lang]
    run(["espeak-ng", "-v", voice, "-s", str(speed), "-p", str(pitch), "-w", str(wav), text])


def duration(path):
    out = run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(path)]).stdout
    return float(out.decode().strip())


def make(lang, key, spoken, tmp, folder):
    wav = Path(tmp) / f"{key}.wav"
    ogg = folder / f"{key}.ogg"
    speak(lang, spoken, wav)
    run(["ffmpeg", "-y", "-loglevel", "error", "-i", str(wav), "-af", RADIO, "-ar", "22050", "-ac", "1", "-c:a", "libvorbis", "-q:a", "2", str(ogg)])
    return key, duration(ogg)


def build(lang, only):
    if lang not in VOICES:
        sys.exit(f"no espeak-ng voice for '{lang}': add it to VOICES in this script")
    lines = voice_lines(lang)
    folder = OUT / lang
    folder.mkdir(parents=True, exist_ok=True)
    index = folder / "index.txt"
    # Clips that were made before stay (a partial run with --only keeps the rest).
    known = {}
    if index.exists():
        for row in index.read_text().splitlines():
            k, _, s = row.partition("\t")
            if s:
                known[k] = float(s)
    wanted = [(k, sp) for k, _, sp in lines if not only or k.startswith(only)]
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(max_workers=8) as pool:
        for key, secs in pool.map(lambda kv: make(lang, kv[0], kv[1], tmp, folder), wanted):
            known[key] = secs
    keys = {k for k, _, _ in lines}
    for stale in [k for k in known if k not in keys]:
        (folder / f"{stale}.ogg").unlink(missing_ok=True)
        del known[stale]
    index.write_text("".join(f"{k}\t{known[k]:.2f}\n" for k in sorted(known)))
    print(f"{lang}: {len(wanted)} clips made, {len(known)} in the index")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("lang", nargs="*", help="language codes (default: all)")
    ap.add_argument("--only", default="", help="only keys starting with this")
    args = ap.parse_args()
    for lang in args.lang or languages():
        build(lang, args.only)


main()
