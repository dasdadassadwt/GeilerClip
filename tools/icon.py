"""Draws the icons in res/: a replay arrow around a play sign. Run again after changing the look."""
from PIL import Image, ImageDraw
import os, math
def draw(n, ink, plate):
    k = 8; s = n * k; im = Image.new('RGBA', (s, s)); d = ImageDraw.Draw(im); u = s / 32
    if plate: d.rounded_rectangle((1 * u, 1 * u, 31 * u, 31 * u), 7.5 * u, '#2c323d')
    r, t = (10.2, 3.0) if plate else (13, 4.2)
    d.arc(((16 - r) * u, (16 - r) * u, (16 + r) * u, (16 + r) * u), -50, 250, ink, int(t * u))
    a = math.radians(250); m = r - t / 2; x, y = 16 + m * math.cos(a), 16 + m * math.sin(a); q = t * 1.35
    dx, dy = -math.sin(a), math.cos(a); nx, ny = math.cos(a), math.sin(a)
    d.polygon([((x + nx * q) * u, (y + ny * q) * u), ((x - nx * q) * u, (y - ny * q) * u), ((x + dx * q * 1.5) * u, (y + dy * q * 1.5) * u)], ink)
    p = 1 if plate else 1.25
    d.polygon([((16 - 3 * p) * u, (16 - 4.8 * p) * u), ((16 - 3 * p) * u, (16 + 4.8 * p) * u), ((16 + 5.2 * p) * u, 16 * u)], '#f0f2f6' if plate else ink)
    return im.resize((n, n), Image.LANCZOS)
here = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'res')
for name, ink, plate, sizes in [('geilerclip', '#5fc9c0', 1, (16, 20, 24, 32, 48, 64, 256)), ('idle', '#8a94a3', 0, (16, 20, 24, 32)), ('ready', '#5fc9c0', 0, (16, 20, 24, 32)), ('recording', '#f0625d', 0, (16, 20, 24, 32))]:
    v = [draw(n, ink, plate) for n in sizes]
    v[-1].save(os.path.join(here, name + '.ico'), append_images=v[:-1], sizes=[i.size for i in v])
    if plate: v[-1].save(os.path.join(here, name + '.png'))
