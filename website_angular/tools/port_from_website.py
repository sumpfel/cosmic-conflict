#!/usr/bin/env python3
"""Übernimmt die Seiteninhalte der statischen Website (website/*.html) in die Angular-Seiten.

    python website_angular/tools/port_from_website.py

Für jede Seite wird nur der Teil zwischen <main id="inhalt"> und </main> übernommen und
nach src/app/<name>-page/<name>-page.html geschrieben (index.html → start-page). Dabei:

  <div class="model-view" data-model=… data-spin=…>   → <app-model-view model=… spin=… />
  <span data-model-name="id">…</span>                  → {{ id.name() }}
  <div class="hangar" …> … </div>                      → <app-hangar keys/categories start [tabs] teams />
  <tbody data-target-matrix>                           → Tabelle aus den Spieldaten (@for)
  <button data-view-mode=… data-for=…>                 → Umschalter Textur / Clay / Drahtgitter
  href="seite.html#anker" / href="#anker"              → routerLink="/seite" fragment="anker"
  @                                                    → &#64; (Sonderzeichen in Angular-Templates)

Die passende <name>-page.ts wird mit erzeugt. Navigation, Footer und <head> stehen in Angular
nur einmal (src/app/layout/, src/index.html) und werden hier NICHT übernommen.
Bilder, Schriften und Vendor-Dateien: siehe README.md (Abschnitt „Aus website/ übernehmen“).
"""
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[1]
WEB = ROOT.parent / "website"
APP = ROOT / "src" / "app"

PAGES = {  # Datei in website/ → (Ordner/Dateiname, Klassenname, Routen-Pfad)
    "index": ("start", "Start", "/"),
    "download": ("download", "Download", "/download"),
    "erklaerung": ("erklaerung", "Erklaerung", "/erklaerung"),
    "konzept": ("konzept", "Konzept", "/konzept"),
    "entwicklung": ("entwicklung", "Entwicklung", "/entwicklung"),
    "combat": ("combat", "Combat", "/combat"),
    "hosting": ("hosting", "Hosting", "/hosting"),
    "community": ("community", "Community", "/community"),
    "team": ("team", "Team", "/team"),
}
VIEW_ATTRS = {"data-model": "model", "data-spin": "spin", "data-angle": "angle",
              "data-pitch": "pitch", "data-zoom": "zoom", "data-team": "team"}


def camel(s: str) -> str:
    return re.sub(r"-(\w)", lambda m: m.group(1).upper(), s)


def attrs(tag: str) -> list[tuple[str, str]]:
    return re.findall(r'([\w-]+)(?:="([^"]*)")?', tag)


def element_end(s: str, start: int) -> int:
    """Ende des <div>, das bei start beginnt (verschachtelte divs mitgezählt)."""
    depth = 0
    for m in re.finditer(r"<div\b|</div>", s[start:]):
        depth += 1 if m.group(0) == "<div" else -1
        if depth == 0:
            return start + m.end()
    raise ValueError("kein schließendes </div>")


def model_view(m: re.Match) -> str:
    out = []
    for k, v in attrs(m.group(1)):
        if k == "id":
            out.insert(0, "#" + camel(v))
        elif k in VIEW_ATTRS:
            out.append(f'{VIEW_ATTRS[k]}="{v}"')
        elif k != "class":
            out.append(f'{k}="{v}"')
    return "<app-model-view " + " ".join(out) + " />"


def hangars(s: str) -> str:
    while (i := s.find('<div class="hangar"')) >= 0:
        end = element_end(s, i)
        block = s[i:end]
        opening = dict(attrs(block[: block.index(">")]))
        out = []
        for src, dst in (("data-keys", "keys"), ("data-categories", "categories"), ("data-start", "start")):
            if opening.get(src):
                out.append(f'{dst}="{opening[src]}"')
        tabs = re.findall(r'data-filter="([\w-]+)"[^>]*>([^<]+)</button>', block)
        if tabs:
            lit = ", ".join(f"{{ filter: '{f}', label: '{label.strip()}' }}" for f, label in tabs)
            out.append(f'[tabs]="[{lit}]"')
        if "data-team-swatch" in block:
            out.append("teams")
        s = s[:i] + "<app-hangar " + " ".join(out) + " />" + s[end:]
    return s


MATRIX = """<tbody>
          @for (m of armed(); track m.key) {
            <tr>
              <th scope="row">{{ m.name }}</th><td>{{ m.categoryLabel }}</td>
              <td>{{ fmt(m.weapon!.damage) }}</td><td>{{ fmt(m.weapon!.range) }} m</td>
              <td [class]="m.weapon!.ground ? 'yes' : 'no'">{{ m.weapon!.ground ? '●' : '–' }}</td>
              <td [class]="m.weapon!.space ? 'yes' : 'no'">{{ m.weapon!.space ? '●' : '–' }}</td>
            </tr>
          } @empty {
            \\1
          }
        </tbody>"""


def convert(name: str, s: str) -> tuple[str, list[str]]:
    a = s.index('<main id="inhalt">') + len('<main id="inhalt">')
    s = s[a: s.index("</main>")].strip("\n") + "\n"

    s = s.replace("@", "&#64;")  # vor allen eingefügten @for/@empty
    s = hangars(s)
    s = re.sub(r'<div class="model-view"([^>]*)></div>', model_view, s)
    s = re.sub(r'<span data-model-name="([\w-]+)">[^<]*</span>',
               lambda m: "{{ " + camel(m.group(1)) + ".name() }}", s)

    has_matrix = "data-target-matrix" in s
    s = re.sub(r"<tbody data-target-matrix>\s*(.*?)\s*</tbody>", MATRIX, s, flags=re.S)

    modes = []
    def mode_button(m: re.Match) -> str:
        mode, target, label = m.group(1), camel(m.group(2)), m.group(3)
        if target not in modes:
            modes.append(target)
        return (f'<button type="button" [attr.aria-pressed]="{target}Mode() === \'{mode}\'" '
                f'(click)="{target}Mode.set(\'{mode}\')">{label}</button>')
    s = re.sub(r'<button type="button" data-view-mode="(\w+)" data-for="([\w-]+)"[^>]*>([^<]+)</button>',
               mode_button, s)
    for t in modes:
        s = s.replace(f"<app-model-view #{t} ", f'<app-model-view #{t} [mode]="{t}Mode()" ', 1)

    s = s.replace('href="index.html"', 'routerLink="/"')
    s = re.sub(r'href="index\.html#([\w-]+)"', r'routerLink="/" fragment="\1"', s)
    s = re.sub(r'href="(\w+)\.html#([\w-]+)"', r'routerLink="/\1" fragment="\2"', s)
    s = re.sub(r'href="(\w+)\.html"', r'routerLink="/\1"', s)
    s = re.sub(r'href="#([\w-]+)"', rf'routerLink="{PAGES[name][2]}" fragment="\1"', s)
    s = s.replace("data-model = Modellname", "model = Modellname")
    s = s.replace("data-keys: welche Modelle", "keys: welche Modelle")

    extras = (["matrix"] if has_matrix else []) + [f"mode:{t}" for t in modes]
    return s, extras


def component(name: str, s: str, extras: list[str]) -> str:
    folder, cls, _ = PAGES[name]
    core = ["Component"]
    imports = []  # (Klasse, Importzeile)
    if "routerLink=" in s:
        imports.append(("RouterLink", "import { RouterLink } from '@angular/router';"))
    if "data-bg=" in s:
        imports.append(("BgSlot", "import { BgSlot } from '../shared/bg-slot';"))
    if "<app-hangar" in s:
        imports.append(("Hangar", "import { Hangar } from '../showroom/hangar';"))
    if "<app-model-view" in s:
        imports.append(("ModelView", "import { ModelView } from '../showroom/model-view';"))

    body, extra_imports = [], []
    if "matrix" in extras:
        core += ["computed", "inject"]
        extra_imports.append("import { Showroom } from '../showroom/showroom';")
        body.append(
            "  private readonly showroom = inject(Showroom);\n\n"
            "  /** Tabelle „Wer trifft wen?“: alle bewaffneten Einheiten aus den Spieldaten */\n"
            "  protected readonly armed = computed(() => (this.showroom.manifest()?.models ?? []).filter((m) => m.weapon));\n\n"
            "  protected fmt(n: number): string {\n"
            "    return Number.isInteger(n) ? String(n) : n.toFixed(1);\n"
            "  }")
    targets = [e.split(":")[1] for e in extras if e.startswith("mode:")]
    if targets:
        core.append("signal")
        extra_imports.append("import type { ViewMode } from '../showroom/manifest';")
        for t in targets:
            body.insert(0, f"  /** Darstellung von #{t} (Textur / Clay / Drahtgitter) */\n"
                           f"  protected readonly {t}Mode = signal<ViewMode>('pbr');")

    head = f"import {{ {', '.join(core)} }} from '@angular/core';\n"
    head += "".join(line + "\n" for _, line in imports) + "".join(line + "\n" for line in extra_imports)
    inner = ("\n" + "\n\n".join(body) + "\n") if body else ""
    return (f"// Erzeugt von tools/port_from_website.py aus website/{name}.html\n{head}\n"
            f"@Component({{\n"
            f"  imports: [{', '.join(c for c, _ in imports)}],\n"
            f"  selector: 'app-{folder}-page',\n"
            f"  templateUrl: './{folder}-page.html',\n"
            f"}})\n"
            f"export class {cls}Page {{{inner}}}\n")


def main() -> None:
    for name, (folder, _, _) in PAGES.items():
        src = (WEB / f"{name}.html").read_text(encoding="utf-8")
        html, extras = convert(name, src)
        d = APP / f"{folder}-page"
        d.mkdir(exist_ok=True)
        (d / f"{folder}-page.html").write_text(
            f"<!-- Erzeugt von tools/port_from_website.py aus website/{name}.html -->\n" + html,
            encoding="utf-8", newline="\n")
        (d / f"{folder}-page.ts").write_text(component(name, html, extras), encoding="utf-8", newline="\n")
        print(f"{name + '.html':18} -> {folder}-page   {', '.join(extras)}")


if __name__ == "__main__":
    main()
