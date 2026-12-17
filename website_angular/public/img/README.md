# Bildplätze

Alle Bilder, die die Website erwartet. Eine Datei mit genau diesem Namen in den passenden Ordner
legen – sie erscheint automatisch. Solange ein Bild fehlt, zeigt die Seite eine feine Schraffur
und oben links den erwarteten Dateinamen.

Andere Dateiendung (z. B. `.webp` oder `.png`)? Dann im HTML das `data-bg="…"` anpassen.
Die 3D-Modelle sind keine Bilder – die kommen aus `assets/3d/` (siehe `../README.md`).

## Empfohlene Größen

| Art | Seitenverhältnis | Größe |
|---|---|---|
| `hero.jpg` (Seitenkopf), `parallax.jpg`, Bänder | breit, Motiv eher rechts | 1920×1080 (mind. 1600 breit) |
| Bilder neben Text (`intro.jpg`, `planet.jpg` …) | 4:3 | 1200×900 |
| Feature-Bilder | 4:3 | 800×600 |
| Vorschaubilder in Listen (`news-*`, `devlog-*`, `event-*`, Themen) | 16:10 | 640×400 |
| Hochformat (`install.jpg`, `roadmap.jpg`, `mitglied-*` …) | 4:5 | 800×1000 |
| Screenshots / Galerie | beliebig, wird zugeschnitten | mind. 1280×720 |
| `architektur.png` | 21:9 | 2100×900 |
| `og-image.jpg` (Vorschau beim Teilen) | 1,91:1 | 1200×630 |

Tipp: Fotos als `.jpg` (Qualität ~80 %), Grafiken mit Transparenz als `.png`. Hintergrundbilder
über 500 KB machen die Seite langsam – vorher verkleinern.

## Woher die Bilder kommen

Alle Bilder auf der Website sind Aufnahmen aus dem Spiel (Screenshot-Hook des Clients) bzw. vom
Skript gezeichnete Diagramme. `tools/make_images.py` schneidet sie zu, verkleinert sie und legt
sie hier ab – dort steht auch, mit welchen Einstellungen jede Aufnahme gemacht wurde. Nach
größeren Änderungen am Spiel: Aufnahmen neu machen und das Skript noch einmal laufen lassen.

Ein Bild von Hand ersetzen geht trotzdem: Datei mit demselben Namen drüberlegen.

## Noch offen (71 Bildplätze, 64 gefüllt)

Diese Plätze brauchen echte Fotos und zeigen bis dahin die Schraffur:

- `img/team/gruppe.jpg` – Gruppenfoto (16:9, 1600×900)
- `img/team/mitglied-1.jpg` … `mitglied-6.jpg` – Porträts (4:5, 800×1000)

`img/shared/logo.svg` ist das Logo (Navigation, Favicon, Footer) – eine Vektorgrafik, kein
Bildplatz; Farben wie unter `:root` in `css/style.css`.

`img/shared/og-image.jpg` ist kein Bildplatz, sondern das Vorschaubild beim Teilen (Discord,
WhatsApp …) und wird in jeder Seite im `<head>` angegeben.
