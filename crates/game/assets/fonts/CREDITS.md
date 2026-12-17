# Font credits

The same fonts as the project website (`website/css/style.css`), embedded into the client by
`crates/game/src/ui/theme.rs`. Both are licensed under the SIL Open Font License 1.1 (free to use,
embed and redistribute with the game; the licence texts are next to the fonts).

| File | Font | Author | Source | Licence |
|---|---|---|---|---|
| `Archivo.ttf` | Archivo (variable: weight 100–900, width 62–125) | The Archivo Project Authors (Omnibus-Type) | [google/fonts `ofl/archivo`](https://github.com/google/fonts/tree/main/ofl/archivo) | OFL 1.1 (`OFL-Archivo.txt`) |
| `IBMPlexMono-Medium.ttf` | IBM Plex Mono Medium | IBM Corp. | [google/fonts `ofl/ibmplexmono`](https://github.com/google/fonts/tree/main/ofl/ibmplexmono) | OFL 1.1 (`OFL-IBMPlexMono.txt`) |
| `lang-regular.otf`, `lang-bold.otf` | Noto Sans CJK JP (Regular, Bold), **subset** to the characters of `assets/lang/*.ron` plus kana and punctuation by `tools/make_lang_font.py` | Google / Adobe (Source Han Sans) | [notofonts/noto-cjk](https://github.com/notofonts/noto-cjk) | OFL 1.1 (`OFL-NotoSansCJK.txt`) |

The two `lang-*` files are the fallback for scripts Archivo and IBM Plex Mono lack (Japanese today).
They are appended to every font family of the interface, so Latin text keeps its own font. After
translating new text run `python3 tools/make_lang_font.py` — a missing glyph shows as an empty box.
