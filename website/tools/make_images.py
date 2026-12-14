"""Fills the website's image slots (website/img/...) from screenshots of the game.

    python3 website/tools/make_images.py SHOTS_DIR      # needs Pillow (pip install pillow)

SHOTS_DIR holds 1920x1080 PNGs taken with the client's screenshot hook (see
docs/ARCHITECTURE.md -> dev helpers), every run through `cargo run` with
CC_WINDOW_SCALE=1 CC_MUTE=1 CC_SCREENSHOT=SHOTS_DIR/<name>.png and a settings.ron with
colour 6 (orange) and graphics Ultra in its own XDG_CONFIG_HOME. Window: 1920x1080
(floating). Names and the extra variables used for each:

  t3            CC_AUTOSTART=1 CC_SHOWCASE=1 CC_NO_HUD=1 CC_SEED=3
  base_desert   CC_AUTOSTART=1 CC_SHOWCASE=1 CC_NO_HUD=1 CC_SEED=77
  hud_select    CC_AUTOSTART=1 CC_SHOWCASE=1 CC_SEED=3 CC_SELECT=command_center
  research      CC_AUTOSTART=1 CC_SHOWCASE=research CC_SEED=3
  battle_a/c    CC_AUTOSTART=1 CC_SHOWCASE=battle CC_NO_HUD=1 CC_SEED=3 CC_BOTS=1 (after 12 s)
  battle_d      ... battle_c + CC_CAM_DIST=110 CC_CAM_TILT=58 CC_CAM_HEADING=35
  system_close  CC_AUTOSTART=1 CC_NO_HUD=1 CC_SEED=3 CC_SIZE=huge CC_SYSTEM_VIEW=1 CC_CAM_DIST=1300
  system_giants CC_AUTOSTART=1 CC_NO_HUD=1 CC_SEED=7 CC_SIZE=large CC_SYSTEM_VIEW=1   (after the merge: random systems)
  crescent      CC_AUTOSTART=1 CC_SHOWCASE=1 CC_NO_HUD=1 CC_SEED=3
                CC_FREE_POS=643.2,45.6,-131.7 CC_FREE_CAM=-15.2,-45.6,183.7
  silhouette    ... CC_FREE_POS=825,20,40 CC_FREE_CAM=-1,-0.1,0.05
  ground_base   ... CC_FREE_POS=564.9,31.8,1.9 CC_FREE_CAM=8.2,-5.6,45.8
  first_person  CC_AUTOSTART=1 CC_SHOWCASE=1 CC_NO_HUD=1 CC_SEED=3 CC_FIRST_PERSON=1
  biome_*       CC_AUTOSTART=1 CC_NO_HUD=1 CC_SIZE=huge CC_CAM_DIR=sun and
                terran CC_SEED=5 CC_FOCUS=3 · jungle 19/2 · desert 8/4 · ice 20/2 ·
                volcanic 22/2 · toxic 23/1
  menu_main     (no CC_AUTOSTART) · menu_skirmish / menu_host: CC_MENU=skirmish / host
  lobby         CC_AUTOSTART=lobby CC_BOTS=3 CC_BOT=hard:random

The script also draws the architecture and network diagrams and the server terminal.
"""
import os
import sys
from PIL import Image, ImageDraw, ImageEnhance, ImageFont

S = os.path.join(sys.argv[1], "") if len(sys.argv) > 1 else sys.exit(__doc__)
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..")) + "/"
IMG = ROOT + "website/img/"
FONTS = ROOT + "crates/game/assets/fonts/"

INK, INK2, LINE, LINE2 = (12, 13, 15), (18, 19, 22), (37, 39, 44), (56, 59, 66)
PAPER, DIM, FAINT, SIGNAL = (235, 231, 223), (156, 152, 143), (102, 99, 93), (250, 140, 40)


def sans(size, weight=600, width=100):
    f = ImageFont.truetype(FONTS + "Archivo.ttf", size)
    f.set_variation_by_axes([weight, width])
    return f


def mono(size):
    return ImageFont.truetype(FONTS + "IBMPlexMono-Medium.ttf", size)


_cache = {}


def src(name):
    if name not in _cache:
        im = Image.open(S + name + ".png").convert("RGB")
        if name.startswith("battle"):  # matches with a bot are lit more dimly (farther from the sun)
            lut = [min(255, int(255 * ((i / 255) ** 0.8) * 1.06)) for i in range(256)]
            im = ImageEnhance.Color(im.point(lut * 3)).enhance(1.08)
        if name == "lobby":  # replace the machine's LAN address with an example
            d = ImageDraw.Draw(im)
            d.rectangle((850, 118, 1110, 152), fill=(13, 14, 17))
            d.text((856, 121), "192.168.1.20:47900", font=mono(20), fill=PAPER)
        _cache[name] = im
    return _cache[name]


def crop(im, w, h, fx=0.5, fy=0.5, zoom=1.0):
    """Crops `im` to the aspect w:h around (fx, fy) (0..1), `zoom` > 1 cuts closer."""
    W, H = im.size
    ar = w / h
    cw, ch = (W, W / ar) if W / H < ar else (H * ar, H)
    cw, ch = cw / zoom, ch / zoom
    x = min(max(fx * W - cw / 2, 0), W - cw)
    y = min(max(fy * H - ch / 2, 0), H - ch)
    return im.crop((round(x), round(y), round(x + cw), round(y + ch))).resize((w, h), Image.LANCZOS)


def save(path, im, quality=80):
    full = IMG + path
    os.makedirs(os.path.dirname(full), exist_ok=True)
    if path.endswith(".png"):
        im.save(full, optimize=True)
    else:
        im.save(full, quality=quality, optimize=True, progressive=True)


HERO = (1920, 900)
BAND = (1920, 800)
R43 = (1200, 900)
FEAT = (800, 600)
THUMB = (640, 400)
PORTRAIT = (960, 1200)
SHOT = (1600, 900)

JOBS = [
    # shared
    ("shared/cta.jpg", "silhouette", BAND, 0.62, 0.5, 1.0),
    ("shared/og-image.jpg", "t3", (1200, 630), 0.5, 0.5, 1.0),
    # start
    ("start/hero.jpg", "crescent", (1920, 1080), 0.36, 0.5, 1.12),
    ("start/intro.jpg", "t3", R43, 0.5, 0.55, 1.0),
    ("start/feature-1.jpg", "crescent", FEAT, 0.5, 0.5, 1.45),
    ("start/feature-2.jpg", "base_desert", FEAT, 0.42, 0.55, 1.5),
    ("start/feature-3.jpg", "t3", FEAT, 0.78, 0.32, 1.55),
    ("start/feature-4.jpg", "menu_skirmish", FEAT, 0.68, 0.42, 1.7),
    ("start/parallax.jpg", "system_close", (1920, 1080), 0.5, 0.5, 1.0),
    ("start/screenshot-1.jpg", "ground_base", SHOT, 0.5, 0.5, 1.0),
    ("start/screenshot-2.jpg", "battle_c", SHOT, 0.5, 0.5, 1.0),
    ("start/screenshot-3.jpg", "research", SHOT, 0.5, 0.5, 1.0),
    ("start/screenshot-4.jpg", "first_person", SHOT, 0.5, 0.5, 1.0),
    ("start/screenshot-5.jpg", "biome_volcanic", SHOT, 0.5, 0.5, 1.0),
    ("start/screenshot-6.jpg", "base_desert", SHOT, 0.5, 0.5, 1.0),
    ("start/screenshot-7.jpg", "hud_select", SHOT, 0.5, 0.5, 1.0),
    ("start/news-1.jpg", "system_giants", THUMB, 0.53, 0.55, 1.1),
    ("start/news-2.jpg", "hud_select", THUMB, 0.5, 0.75, 1.6),
    ("start/news-3.jpg", "system_close", THUMB, 0.5, 0.5, 1.5),
    # download
    ("download/hero.jpg", "biome_terran", HERO, 0.5, 0.45, 1.0),
    ("download/install.jpg", "menu_main", PORTRAIT, 0.27, 0.5, 1.0),
    ("download/hilfe.jpg", "biome_ice", (1920, 700), 0.5, 0.4, 1.0),
    # erklaerung
    ("erklaerung/hero.jpg", "ground_base", HERO, 0.5, 0.45, 1.0),
    ("erklaerung/konzept.jpg", "crescent", THUMB, 0.5, 0.5, 1.4),
    ("erklaerung/entwicklung.jpg", "research", THUMB, 0.45, 0.4, 1.5),
    ("erklaerung/combat.jpg", "battle_c", THUMB, 0.45, 0.45, 1.4),
    ("erklaerung/hosting.jpg", "lobby", THUMB, 0.4, 0.5, 1.4),
    ("erklaerung/hud.jpg", "hud_select", (1920, 1080), 0.5, 0.5, 1.0),
    ("erklaerung/steuerung.jpg", "first_person", PORTRAIT, 0.62, 0.5, 1.0),
    # konzept
    ("konzept/hero.jpg", "crescent", HERO, 0.5, 0.5, 1.0),
    ("konzept/planet.jpg", "silhouette", R43, 0.6, 0.5, 1.3),
    ("konzept/ressourcen.jpg", "base_desert", R43, 0.5, 0.5, 1.1),
    ("konzept/expansion.jpg", "system_close", R43, 0.45, 0.5, 1.25),
    ("konzept/sieg.jpg", "battle_d", R43, 0.55, 0.5, 1.0),
    ("konzept/parallax.jpg", "silhouette", (1920, 1080), 0.5, 0.5, 1.0),
    ("konzept/biom-1.jpg", "biome_terran", FEAT, 0.5, 0.5, 1.0),
    ("konzept/biom-2.jpg", "biome_jungle", FEAT, 0.5, 0.5, 1.0),
    ("konzept/biom-3.jpg", "biome_desert", FEAT, 0.5, 0.5, 1.0),
    ("konzept/biom-4.jpg", "biome_ice", FEAT, 0.5, 0.5, 1.0),
    ("konzept/biom-5.jpg", "biome_volcanic", FEAT, 0.5, 0.5, 1.0),
    ("konzept/biom-6.jpg", "biome_toxic", FEAT, 0.5, 0.5, 1.0),
    # entwicklung
    ("entwicklung/hero.jpg", "base_desert", HERO, 0.5, 0.5, 1.0),
    ("entwicklung/concept-2.jpg", "menu_main", R43, 0.3, 0.5, 1.0),
    ("entwicklung/concept-3.jpg", "research", R43, 0.45, 0.45, 1.15),
    ("entwicklung/concept-4.jpg", "first_person", R43, 0.55, 0.5, 1.0),
    ("entwicklung/devlog-1.jpg", "system_giants", THUMB, 0.53, 0.55, 1.1),
    ("entwicklung/devlog-2.jpg", "menu_host", THUMB, 0.3, 0.4, 1.5),
    ("entwicklung/devlog-3.jpg", "silhouette", THUMB, 0.6, 0.5, 1.2),
    ("entwicklung/devlog-4.jpg", "lobby", THUMB, 0.35, 0.45, 1.5),
    ("entwicklung/roadmap.jpg", "ground_base", PORTRAIT, 0.45, 0.5, 1.0),
    # combat
    ("combat/hero.jpg", "battle_c", HERO, 0.5, 0.45, 1.0),
    ("combat/intro.jpg", "battle_d", R43, 0.5, 0.5, 1.0),
    ("combat/taktik.jpg", "battle_a", (1920, 1080), 0.5, 0.5, 1.0),
    # hosting
    ("hosting/hero.jpg", "system_close", HERO, 0.5, 0.5, 1.15),
    ("hosting/im-spiel.jpg", "menu_host", (960, 600), 0.5, 0.5, 1.0),
    ("hosting/lobby.jpg", "lobby", R43, 0.5, 0.5, 1.0),
    # community
    ("community/hero.jpg", "first_person", HERO, 0.5, 0.5, 1.0),
    ("community/discord.jpg", "biome_jungle", HERO, 0.5, 0.45, 1.0),
    # team
    ("team/hero.jpg", "silhouette", HERO, 0.55, 0.5, 1.0),
    ("team/projekt.jpg", "menu_main", R43, 0.8, 0.5, 1.6),
    ("team/mitmachen.jpg", "biome_toxic", BAND, 0.5, 0.45, 1.0),
]

for path, name, (w, h), fx, fy, zoom in JOBS:
    save(path, crop(src(name), w, h, fx, fy, zoom))

# The generated models as one sheet (docs/models_preview.jpg, rendered in Blender Cycles)
prev = Image.open(ROOT + "docs/models_preview.jpg").convert("RGB")
save("entwicklung/concept-1.jpg", crop(prev, *R43, 0.5, 0.5, 1.0))


# ---------- Diagrams in the site's style ----------
def box(d, x, y, w, h, title, sub, accent=False, tag=None):
    d.rectangle((x, y, x + w, y + h), fill=INK2, outline=SIGNAL if accent else LINE2, width=2)
    m = 10
    for cx, cy, sx, sy in ((x, y, 1, 1), (x + w, y, -1, 1), (x, y + h, 1, -1), (x + w, y + h, -1, -1)):
        d.line((cx - sx * 6, cy, cx - sx * 6 - sx * m, cy), fill=DIM, width=1)
    if tag:
        d.text((x + 22, y + 18), tag, font=mono(17), fill=SIGNAL if accent else DIM)
    d.text((x + 22, y + (46 if tag else 24)), title, font=sans(34, 760, 110), fill=PAPER)
    yy = y + (94 if tag else 72)
    for line in sub:
        d.text((x + 22, yy), line, font=mono(18), fill=DIM)
        yy += 28


def arrow(d, a, b, label=None, both=False, color=SIGNAL, dash=False, tip=True):
    (x1, y1), (x2, y2) = a, b
    if dash:
        n = int(max(abs(x2 - x1), abs(y2 - y1)) // 14)
        for i in range(0, n, 2):
            t0, t1 = i / n, min((i + 1) / n, 1)
            d.line((x1 + (x2 - x1) * t0, y1 + (y2 - y1) * t0, x1 + (x2 - x1) * t1, y1 + (y2 - y1) * t1), fill=color, width=3)
    else:
        d.line((x1, y1, x2, y2), fill=color, width=3)
    import math
    def head(px, py, qx, qy):
        ang = math.atan2(qy - py, qx - px)
        for s in (-1, 1):
            d.line((qx, qy, qx - 16 * math.cos(ang + s * 0.45), qy - 16 * math.sin(ang + s * 0.45)), fill=color, width=3)
    if tip:
        head(x1, y1, x2, y2)
    if both:
        head(x2, y2, x1, y1)
    if label:
        mx, my = (x1 + x2) / 2, (y1 + y2) / 2
        f = mono(17)
        tw = d.textlength(label, font=f)
        d.rectangle((mx - tw / 2 - 8, my - 15, mx + tw / 2 + 8, my + 15), fill=INK)
        d.text((mx - tw / 2, my - 11), label, font=f, fill=PAPER)


def grid(d, W, H, step=60):
    for x in range(0, W, step):
        d.line((x, 0, x, H), fill=(17, 18, 21))
    for y in range(0, H, step):
        d.line((0, y, W, y), fill=(17, 18, 21))


# Architecture (21:9)
W, H = 2100, 900
im = Image.new("RGB", (W, H), INK)
d = ImageDraw.Draw(im)
grid(d, W, H)
d.text((60, 44), "ARCHITEKTUR · EIN CARGO-WORKSPACE, SECHS CRATES", font=mono(20), fill=DIM)
box(d, 60, 130, 560, 300, "cosmic-conflict", ["Bevy 0.20 + egui", "Grafik, Oberfläche, Eingabe", "zeigt nur, was der Server schickt"], tag="CLIENT · crates/game")
box(d, 770, 130, 560, 300, "cc_server", ["Lobby, Bots, LAN-Suche", "startet die Partie", "auch im Client eingebaut (Host)"], accent=True, tag="SERVER")
box(d, 1480, 130, 560, 300, "cc_sim", ["die Spielregeln, autoritativ", "Einheiten, Kampf, Forschung", "fester Takt, deterministisch"], tag="SIMULATION")
box(d, 770, 560, 560, 260, "cc_bot", ["Computergegner", "spielen über dieselben Befehle", "wie Menschen"], tag="KI")
box(d, 60, 560, 560, 260, "cc_protocol", ["Nachrichten Client ↔ Server", "TCP, postcard-kodiert", "PROTOCOL_VERSION 5"], tag="PROTOKOLL")
box(d, 1480, 560, 560, 260, "cc_core", ["Inhalte aus data/*.ron", "Sternsystem aus dem Seed", "Regeln, Forschungswerte"], tag="KERN")
arrow(d, (620, 250), (770, 250), "Befehle", both=False)
arrow(d, (770, 330), (620, 330), "Zustand", both=False)
arrow(d, (1330, 280), (1480, 280), "Takt", both=True)
arrow(d, (1050, 560), (1050, 430), None, color=DIM)
arrow(d, (340, 560), (340, 430), None, color=LINE2, dash=True)
arrow(d, (1760, 560), (1760, 430), None, color=LINE2, dash=True)
d.text((60, H - 52), "Durchgezogen: Daten im Spiel · gestrichelt: gemeinsamer Code (beide Seiten lesen dieselben Regeln und erzeugen dasselbe Sternsystem)", font=mono(17), fill=FAINT)
save("entwicklung/architektur.png", im)

# Network sketch (4:3)
W, H = 1200, 900
im = Image.new("RGB", (W, H), INK)
d = ImageDraw.Draw(im)
grid(d, W, H)
d.text((50, 40), "NETZWERK · EIN SERVER, BIS ZU 8 SPIELER", font=mono(18), fill=DIM)
box(d, 370, 110, 460, 230, "Host / cc-server", ["TCP 47900 · Spiel", "UDP 47901 · LAN-Suche", "rechnet die ganze Partie"], accent=True, tag="SERVER")
box(d, 50, 560, 330, 230, "Spieler 1", ["im selben Netz", "findet das Spiel", "automatisch"], tag="LAN")
box(d, 435, 560, 330, 230, "Spieler 2", ["im selben Netz", "oder per Adresse"], tag="LAN")
box(d, 820, 560, 330, 230, "Spieler 3", ["über das Internet:", "Adresse + Port,", "Port freigeben"], tag="INTERNET")
arrow(d, (215, 560), (480, 340), "TCP", both=True)
arrow(d, (600, 560), (600, 340), "TCP", both=True)
arrow(d, (985, 560), (720, 340), "TCP", both=True)
arrow(d, (100, 560), (100, 225), None, color=DIM, dash=True, tip=False)
arrow(d, (100, 225), (366, 225), None, color=DIM, dash=True)
d.text((116, 360), "UDP-Broadcast:", font=mono(16), fill=DIM)
d.text((116, 382), "„Gibt es Spiele?“", font=mono(16), fill=DIM)
d.text((50, H - 60), "Computergegner laufen auf dem Server und brauchen keinen Platz im Netzwerk.", font=mono(16), fill=FAINT)
save("hosting/netzwerk.png", im)

# Dedicated server in a terminal (16:10)
W, H = 960, 600
im = Image.new("RGB", (W, H), (10, 11, 13))
d = ImageDraw.Draw(im)
d.rectangle((0, 0, W, 44), fill=INK2)
d.line((0, 44, W, 44), fill=LINE)
d.text((22, 12), "TERMINAL · cc-server", font=mono(16), fill=DIM)
lines = [
    ("$ ", "cargo run --release -p cc_server -- \\", PAPER),
    ("", "    --bots 2 --difficulty hard", PAPER),
    ("", "", PAPER),
    ("", "INFO  cc_server] Cosmic Conflict server", DIM),
    ("", "      listening on 0.0.0.0:47900", DIM),
    ("", "", PAPER),
    ("$ ", "cc-server --help", PAPER),
    ("", "cc-server [--port N] [--name NAME] [--bots N]", DIM),
    ("", "  [--difficulty easy|normal|hard|brutal|insane]", DIM),
    ("", "  [--no-lan]", DIM),
    ("", "  default port 47900; LAN discovery answers", DIM),
    ("", "  on UDP 47901", DIM),
]
y = 74
for p, t, c in lines:
    if p:
        d.text((28, y), p, font=mono(20), fill=SIGNAL)
    d.text((28 + (26 if p else 0), y), t, font=mono(20), fill=c)
    y += 38
d.rectangle((54, y + 4, 66, y + 26), fill=SIGNAL)
save("hosting/server.jpg", im, quality=88)

print("ok", len(JOBS) + 4, "images")
