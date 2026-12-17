# Cosmic Conflict – Website (Angular)

Die Website aus `../website/` als Angular-App (Single Page Application, Angular 22) mit
vorgerenderten Seiten (SSR/Prerender). Alles kommt vom eigenen Server: Schriften, Bootstrap,
Bootstrap Icons und three.js – kein CDN, kein Google Fonts.

## Starten

```sh
npm install
npm start          # → http://localhost:4200
npm run build      # → dist/website_angular/ (9 Seiten vorgerendert)
npm test
```

## Aufbau

```
src/
├── index.html            einziges <html>/<head>/<body> (Meta-Tags, Favicon)
├── styles.scss           globales Stylesheet (= website/css/style.css)
├── vendor/               Bootstrap 5.3.3 + Bootstrap Icons (über angular.json eingebunden)
└── app/
    ├── app.html          Navbar + <router-outlet> + Footer + Bildansicht
    ├── app.routes.ts     eine Route pro Seite
    ├── layout/           site-nav, site-footer (stehen nur hier, nicht in jeder Seite)
    ├── shared/           bg-slot (Bilder per data-bg), lightbox (Bildansicht)
    ├── showroom/         3D-Modelle: <app-model-view>, <app-hangar>, three.js-Kern
    └── *-page/           die 9 Seiten (start, download, erklaerung, konzept, entwicklung,
                          combat, hosting, community, team)
public/
├── assets/3d/            Modelle, Texturen, manifest.json (aus website/assets, ERZEUGT)
├── img/                  Bilder der Seiten (aus website/img)
└── fonts/                Archivo + IBM Plex Mono (SIL OFL 1.1)
```

## Bausteine in den Seiten

```html
<div class="bg-slot" data-bg="img/start/hero.jpg"></div>          <!-- Bild-Slot -->
<div class="bg-slot" data-bg="…" data-zoomable data-caption="…">   <!-- per Klick groß -->
<app-model-view model="tank" spin="0.3" angle="35" pitch="18" zoom="1.3" />
<app-hangar keys="tank,fighter" start="tank" />
<a routerLink="/hosting" fragment="server">…</a>                    <!-- interner Link -->
```

In Templates ist `@` ein Sonderzeichen – als `&#64;` schreiben.

## Aus website/ übernehmen

Solange die statische Seite in `../website/` weiter gepflegt wird, holt man Änderungen so:

```sh
python tools/port_from_website.py       # Seiteninhalte → src/app/*-page/ (überschreibt sie!)
```

Bilder, Modelle und Stylesheet von Hand kopieren:

- `website/img/` → `public/img/`, `website/assets/` → `public/assets/`
- `website/css/style.css` → `src/styles.scss` (dabei `url("../fonts/` → `url("/fonts/`)

Navigation und Footer übernimmt das Skript nicht – die stehen in `src/app/layout/`.
