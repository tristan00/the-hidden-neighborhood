import math
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "assets" / "ui" / "icons"
S = 512
OUT_SZ = 128
WHITE = (255, 255, 255, 255)
SOFT = (248, 250, 255, 195)
MID = (244, 248, 255, 145)
CLEAR = (0, 0, 0, 0)


def canvas():
    return Image.new("RGBA", (S, S), (0, 0, 0, 0))


def pt(x, y):
    return (x * S, y * S)


def pts(coords):
    return [(x * S, y * S) for x, y in coords]


def cubic_bezier(p0, p1, p2, p3, steps=40):
    out = []
    for i in range(steps + 1):
        t = i / steps
        mt = 1.0 - t
        x = mt**3 * p0[0] + 3 * mt**2 * t * p1[0] + 3 * mt * t**2 * p2[0] + t**3 * p3[0]
        y = mt**3 * p0[1] + 3 * mt**2 * t * p1[1] + 3 * mt * t**2 * p2[1] + t**3 * p3[1]
        out.append((x, y))
    return out


def quad_bezier(p0, p1, p2, steps=32):
    out = []
    for i in range(steps + 1):
        t = i / steps
        mt = 1.0 - t
        x = mt**2 * p0[0] + 2 * mt * t * p1[0] + t**2 * p2[0]
        y = mt**2 * p0[1] + 2 * mt * t * p1[1] + t**2 * p2[1]
        out.append((x, y))
    return out


def circle(d, cx, cy, r, fill=WHITE):
    d.ellipse([(cx - r) * S, (cy - r) * S, (cx + r) * S, (cy + r) * S], fill=fill)


def ellipse(d, cx, cy, rx, ry, fill=WHITE):
    d.ellipse([(cx - rx) * S, (cy - ry) * S, (cx + rx) * S, (cy + ry) * S], fill=fill)


def rot_ellipse(img, cx, cy, rx, ry, angle_deg, fill=WHITE):
    layer = canvas()
    ld = ImageDraw.Draw(layer)
    ellipse(ld, 0.5, 0.5, rx, ry, fill=fill)
    layer = layer.rotate(angle_deg, resample=Image.Resampling.BICUBIC, center=(S * 0.5, S * 0.5))
    dx = int(round((cx - 0.5) * S))
    dy = int(round((cy - 0.5) * S))
    shifted = canvas()
    shifted.paste(layer, (dx, dy))
    img.alpha_composite(shifted)


def stroke_poly(d, points, width_frac, fill=WHITE, closed=False):
    w = max(2, int(round(width_frac * S)))
    r = width_frac * 0.5
    p_px = pts(points)
    if closed and len(p_px) > 1:
        p_px = p_px + [p_px[0]]
    d.line(p_px, fill=fill, width=w, joint="curve")
    for x, y in points:
        circle(d, x, y, r, fill=fill)


def stroke_arc(d, cx, cy, r, a0_deg, a1_deg, width_frac, fill=WHITE, steps=48):
    coords = []
    for i in range(steps + 1):
        a = math.radians(a0_deg + (a1_deg - a0_deg) * (i / steps))
        coords.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    stroke_poly(d, coords, width_frac, fill=fill, closed=False)


def subtract_mask(img, mask_fn):
    m = Image.new("L", (S, S), 0)
    md = ImageDraw.Draw(m)
    mask_fn(md)
    arr = np.array(img, dtype=np.uint8)
    ma = np.array(m, dtype=np.float32) / 255.0
    arr[..., 3] = np.round(arr[..., 3].astype(np.float32) * (1.0 - ma)).astype(np.uint8)
    return Image.fromarray(arr, "RGBA")


def round_rect(d, x0, y0, x1, y1, r, fill=WHITE):
    d.rounded_rectangle([x0 * S, y0 * S, x1 * S, y1 * S], radius=r * S, fill=fill)


def icon_health():
    img = canvas()
    d = ImageDraw.Draw(img)
    poly = []
    poly += cubic_bezier((0.50, 0.85), (0.14, 0.62), (0.08, 0.34), (0.24, 0.21), 36)
    poly += cubic_bezier((0.24, 0.21), (0.36, 0.12), (0.48, 0.20), (0.50, 0.31), 24)
    poly += cubic_bezier((0.50, 0.31), (0.52, 0.20), (0.64, 0.12), (0.76, 0.21), 24)
    poly += cubic_bezier((0.76, 0.21), (0.92, 0.34), (0.86, 0.62), (0.50, 0.85), 36)
    d.polygon(pts(poly), fill=WHITE)
    return subtract_mask(img, lambda md: stroke_arc(md, 0.33, 0.35, 0.10, 195, 258, 0.036, fill=90))


def icon_stamina():
    img = canvas()
    d = ImageDraw.Draw(img)
    bolt = [(0.58, 0.10), (0.23, 0.54), (0.48, 0.54), (0.39, 0.90), (0.77, 0.44), (0.52, 0.44)]
    d.polygon(pts(bolt), fill=WHITE)
    inner = [(0.54, 0.21), (0.33, 0.49), (0.50, 0.49)]
    d.polygon(pts(inner), fill=SOFT)
    return img


def icon_hunger():
    img = canvas()
    d = ImageDraw.Draw(img)
    rot_ellipse(img, 0.40, 0.40, 0.25, 0.20, 42, fill=WHITE)
    d = ImageDraw.Draw(img)
    stroke_poly(d, [(0.53, 0.53), (0.74, 0.74)], 0.095, fill=SOFT)
    circle(d, 0.79, 0.72, 0.068, fill=WHITE)
    circle(d, 0.72, 0.79, 0.068, fill=WHITE)
    return subtract_mask(img, lambda md: stroke_arc(md, 0.35, 0.35, 0.11, 190, 265, 0.035, fill=85))


def icon_thirst():
    img = canvas()
    d = ImageDraw.Draw(img)
    drop = []
    drop += cubic_bezier((0.50, 0.11), (0.64, 0.33), (0.80, 0.50), (0.80, 0.65), 36)
    drop += cubic_bezier((0.80, 0.65), (0.80, 0.82), (0.66, 0.90), (0.50, 0.90), 28)
    drop += cubic_bezier((0.50, 0.90), (0.34, 0.90), (0.20, 0.82), (0.20, 0.65), 28)
    drop += cubic_bezier((0.20, 0.65), (0.20, 0.50), (0.36, 0.33), (0.50, 0.11), 36)
    d.polygon(pts(drop), fill=WHITE)
    return subtract_mask(img, lambda md: stroke_arc(md, 0.48, 0.64, 0.18, 125, 195, 0.042, fill=140))


def icon_stealth():
    img = canvas()
    d = ImageDraw.Draw(img)
    eye = []
    eye += quad_bezier((0.10, 0.52), (0.50, 0.18), (0.90, 0.52), 40)
    eye += quad_bezier((0.90, 0.52), (0.50, 0.86), (0.10, 0.52), 40)
    d.polygon(pts(eye), fill=WHITE)
    def carve(md):
        circle(md, 0.50, 0.52, 0.17, fill=255)
        stroke_poly(md, [(0.16, 0.80), (0.84, 0.22)], 0.068, fill=255)
    img = subtract_mask(img, carve)
    d = ImageDraw.Draw(img)
    ellipse(d, 0.50, 0.52, 0.065, 0.12, fill=SOFT)
    stroke_poly(d, [(0.18, 0.82), (0.82, 0.20)], 0.048, fill=WHITE)
    return img


def icon_noise():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.28, 0.50, 0.095, fill=WHITE)
    stroke_arc(d, 0.28, 0.50, 0.22, -52, 52, 0.065, fill=WHITE)
    stroke_arc(d, 0.28, 0.50, 0.37, -56, 56, 0.065, fill=SOFT)
    stroke_arc(d, 0.28, 0.50, 0.52, -58, 58, 0.065, fill=MID)
    return img


def icon_scent():
    img = canvas()
    d = ImageDraw.Draw(img)
    for ox, col, h0, h1 in [(0.30, SOFT, 0.82, 0.24), (0.50, WHITE, 0.86, 0.14), (0.70, SOFT, 0.82, 0.26)]:
        c1 = cubic_bezier((ox, h0), (ox - 0.10, (h0 + h1) * 0.62), (ox + 0.10, (h0 + h1) * 0.38), (ox, h1), 40)
        stroke_poly(d, c1, 0.062, fill=col)
    return img


def icon_paw():
    img = canvas()
    d = ImageDraw.Draw(img)
    pad = []
    pad += cubic_bezier((0.50, 0.48), (0.68, 0.48), (0.78, 0.64), (0.73, 0.77), 24)
    pad += cubic_bezier((0.73, 0.77), (0.68, 0.88), (0.56, 0.83), (0.50, 0.83), 20)
    pad += cubic_bezier((0.50, 0.83), (0.44, 0.83), (0.32, 0.88), (0.27, 0.77), 20)
    pad += cubic_bezier((0.27, 0.77), (0.22, 0.64), (0.32, 0.48), (0.50, 0.48), 24)
    d.polygon(pts(pad), fill=WHITE)
    rot_ellipse(img, 0.21, 0.47, 0.088, 0.118, 22, fill=WHITE)
    rot_ellipse(img, 0.39, 0.29, 0.090, 0.125, 8, fill=WHITE)
    rot_ellipse(img, 0.61, 0.29, 0.090, 0.125, -8, fill=WHITE)
    rot_ellipse(img, 0.79, 0.47, 0.088, 0.118, -22, fill=WHITE)
    return img


def icon_den():
    img = canvas()
    d = ImageDraw.Draw(img)
    mound = [(0.10, 0.82)] + quad_bezier((0.10, 0.82), (0.14, 0.26), (0.50, 0.22), 32)
    mound += quad_bezier((0.50, 0.22), (0.86, 0.26), (0.90, 0.82), 32) + [(0.10, 0.82)]
    d.polygon(pts(mound), fill=WHITE)
    def carve(md):
        hole = [(0.32, 0.84)] + quad_bezier((0.32, 0.84), (0.33, 0.46), (0.50, 0.46), 24)
        hole += quad_bezier((0.50, 0.46), (0.67, 0.46), (0.68, 0.84), 24)
        md.polygon(pts(hole), fill=255)
    img = subtract_mask(img, carve)
    d = ImageDraw.Draw(img)
    round_rect(d, 0.08, 0.78, 0.92, 0.86, 0.04, fill=SOFT)
    return img


def icon_crown():
    img = canvas()
    d = ImageDraw.Draw(img)
    body = [(0.15, 0.74), (0.12, 0.34), (0.34, 0.52), (0.50, 0.24), (0.66, 0.52), (0.88, 0.34), (0.85, 0.74)]
    d.polygon(pts(body), fill=WHITE)
    round_rect(d, 0.15, 0.76, 0.85, 0.86, 0.04, fill=SOFT)
    circle(d, 0.12, 0.31, 0.048, fill=WHITE)
    circle(d, 0.50, 0.20, 0.056, fill=WHITE)
    circle(d, 0.88, 0.31, 0.048, fill=WHITE)
    return img


def icon_sword():
    img = canvas()
    d = ImageDraw.Draw(img)
    blade = [(0.86, 0.14), (0.79, 0.33), (0.40, 0.72), (0.28, 0.60), (0.67, 0.21)]
    d.polygon(pts(blade), fill=WHITE)
    shade = [(0.86, 0.14), (0.79, 0.33), (0.40, 0.72), (0.34, 0.66)]
    d.polygon(pts(shade), fill=SOFT)
    stroke_poly(d, [(0.22, 0.50), (0.50, 0.78)], 0.075, fill=WHITE)
    stroke_poly(d, [(0.33, 0.67), (0.18, 0.82)], 0.078, fill=SOFT)
    circle(d, 0.16, 0.84, 0.062, fill=WHITE)
    return img


def icon_shield():
    img = canvas()
    d = ImageDraw.Draw(img)
    sh = [(0.50, 0.10), (0.84, 0.22)]
    sh += cubic_bezier((0.84, 0.22), (0.84, 0.58), (0.72, 0.78), (0.50, 0.90), 32)
    sh += cubic_bezier((0.50, 0.90), (0.28, 0.78), (0.16, 0.58), (0.16, 0.22), 32)
    d.polygon(pts(sh), fill=WHITE)
    right_half = [(0.50, 0.14), (0.80, 0.25)]
    right_half += cubic_bezier((0.80, 0.25), (0.80, 0.56), (0.69, 0.74), (0.50, 0.85), 28)
    d.polygon(pts(right_half), fill=SOFT)
    return img


def icon_quest():
    img = canvas()
    d = ImageDraw.Draw(img)
    diamond = [(0.50, 0.10), (0.88, 0.50), (0.50, 0.90), (0.12, 0.50)]
    d.polygon(pts(diamond), fill=WHITE)
    def carve(md):
        round_rect(md, 0.455, 0.29, 0.545, 0.56, 0.04, fill=255)
        circle(md, 0.50, 0.67, 0.052, fill=255)
    return subtract_mask(img, carve)


def icon_ally():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.66, 0.34, 0.12, fill=SOFT)
    back_body = [(0.48, 0.80)] + quad_bezier((0.48, 0.80), (0.50, 0.52), (0.66, 0.52), 24)
    back_body += quad_bezier((0.66, 0.52), (0.84, 0.52), (0.88, 0.80), 24)
    d.polygon(pts(back_body), fill=SOFT)
    circle(d, 0.38, 0.30, 0.14, fill=WHITE)
    front_body = [(0.12, 0.84)] + quad_bezier((0.12, 0.84), (0.15, 0.50), (0.38, 0.50), 28)
    front_body += quad_bezier((0.38, 0.50), (0.61, 0.50), (0.64, 0.84), 28)
    d.polygon(pts(front_body), fill=WHITE)
    return img


def icon_food():
    img = canvas()
    d = ImageDraw.Draw(img)
    apple = []
    apple += cubic_bezier((0.50, 0.32), (0.30, 0.24), (0.16, 0.40), (0.20, 0.62), 28)
    apple += cubic_bezier((0.20, 0.62), (0.24, 0.82), (0.38, 0.90), (0.50, 0.84), 24)
    apple += cubic_bezier((0.50, 0.84), (0.62, 0.90), (0.76, 0.82), (0.80, 0.62), 24)
    apple += cubic_bezier((0.80, 0.62), (0.84, 0.40), (0.70, 0.24), (0.50, 0.32), 28)
    d.polygon(pts(apple), fill=WHITE)
    stroke_poly(d, [(0.50, 0.31), (0.53, 0.18)], 0.048, fill=SOFT)
    leaf = quad_bezier((0.53, 0.24), (0.64, 0.10), (0.76, 0.18), 24) + quad_bezier((0.76, 0.18), (0.66, 0.31), (0.53, 0.24), 24)
    d.polygon(pts(leaf), fill=WHITE)
    return subtract_mask(img, lambda md: stroke_arc(md, 0.35, 0.54, 0.10, 160, 235, 0.036, fill=95))


def icon_bedding():
    img = canvas()
    d = ImageDraw.Draw(img)
    round_rect(d, 0.12, 0.30, 0.21, 0.80, 0.035, fill=WHITE)
    round_rect(d, 0.79, 0.50, 0.88, 0.80, 0.035, fill=WHITE)
    round_rect(d, 0.12, 0.62, 0.88, 0.73, 0.03, fill=WHITE)
    rot_ellipse(img, 0.34, 0.51, 0.12, 0.075, -12, fill=WHITE)
    d = ImageDraw.Draw(img)
    blanket = [(0.44, 0.60)] + quad_bezier((0.44, 0.60), (0.48, 0.42), (0.64, 0.42), 24)
    blanket += quad_bezier((0.64, 0.42), (0.82, 0.42), (0.84, 0.60), 24)
    d.polygon(pts(blanket), fill=SOFT)
    return img


def icon_map():
    img = canvas()
    d = ImageDraw.Draw(img)
    p1 = [(0.12, 0.24), (0.37, 0.16), (0.37, 0.76), (0.12, 0.84)]
    p2 = [(0.39, 0.16), (0.61, 0.24), (0.61, 0.84), (0.39, 0.76)]
    p3 = [(0.63, 0.24), (0.88, 0.16), (0.88, 0.76), (0.63, 0.84)]
    d.polygon(pts(p1), fill=WHITE)
    d.polygon(pts(p2), fill=SOFT)
    d.polygon(pts(p3), fill=WHITE)
    return img


def icon_compass():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.50, 0.50, 0.40, fill=WHITE)
    img = subtract_mask(img, lambda md: circle(md, 0.50, 0.50, 0.31, fill=255))
    d = ImageDraw.Draw(img)
    north = [(0.67, 0.33), (0.43, 0.43), (0.57, 0.57)]
    south = [(0.33, 0.67), (0.43, 0.43), (0.57, 0.57)]
    d.polygon(pts(north), fill=WHITE)
    d.polygon(pts(south), fill=SOFT)
    return subtract_mask(img, lambda md: circle(md, 0.50, 0.50, 0.045, fill=255))


def icon_door():
    img = canvas()
    d = ImageDraw.Draw(img)
    round_rect(d, 0.22, 0.12, 0.78, 0.88, 0.05, fill=WHITE)
    img = subtract_mask(img, lambda md: round_rect(md, 0.30, 0.20, 0.70, 0.88, 0.02, fill=255))
    d = ImageDraw.Draw(img)
    leaf = [(0.30, 0.20), (0.62, 0.24), (0.62, 0.86), (0.30, 0.88)]
    d.polygon(pts(leaf), fill=SOFT)
    img = subtract_mask(img, lambda md: circle(md, 0.54, 0.54, 0.040, fill=255))
    d = ImageDraw.Draw(img)
    round_rect(d, 0.14, 0.84, 0.86, 0.90, 0.02, fill=WHITE)
    return img


def icon_drain():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.50, 0.50, 0.40, fill=WHITE)
    def carve(md):
        circle(md, 0.50, 0.50, 0.30, fill=255)
    img = subtract_mask(img, carve)
    d = ImageDraw.Draw(img)
    for y in (0.34, 0.45, 0.55, 0.66):
        dx = math.sqrt(max(0.01, 0.32**2 - (y - 0.50)**2))
        round_rect(d, 0.50 - dx, y - 0.028, 0.50 + dx, y + 0.028, 0.015, fill=SOFT)
    round_rect(d, 0.47, 0.18, 0.53, 0.82, 0.015, fill=WHITE)
    return img


def icon_tree():
    img = canvas()
    d = ImageDraw.Draw(img)
    round_rect(d, 0.44, 0.54, 0.56, 0.88, 0.03, fill=SOFT)
    circle(d, 0.50, 0.31, 0.21, fill=WHITE)
    circle(d, 0.33, 0.45, 0.17, fill=WHITE)
    circle(d, 0.67, 0.45, 0.17, fill=WHITE)
    circle(d, 0.50, 0.49, 0.19, fill=WHITE)
    round_rect(d, 0.30, 0.84, 0.70, 0.90, 0.03, fill=MID)
    return img


def icon_car():
    img = canvas()
    d = ImageDraw.Draw(img)
    cabin = [(0.24, 0.48), (0.34, 0.28), (0.64, 0.28), (0.76, 0.48)]
    d.polygon(pts(cabin), fill=WHITE)
    round_rect(d, 0.12, 0.46, 0.88, 0.70, 0.07, fill=WHITE)
    def carve(md):
        win = [(0.31, 0.46), (0.38, 0.33), (0.61, 0.33), (0.69, 0.46)]
        md.polygon(pts(win), fill=255)
        circle(md, 0.29, 0.70, 0.125, fill=255)
        circle(md, 0.71, 0.70, 0.125, fill=255)
    img = subtract_mask(img, carve)
    d = ImageDraw.Draw(img)
    circle(d, 0.29, 0.70, 0.095, fill=WHITE)
    circle(d, 0.71, 0.70, 0.095, fill=WHITE)
    return subtract_mask(img, lambda md: (circle(md, 0.29, 0.70, 0.042, fill=255), circle(md, 0.71, 0.70, 0.042, fill=255)))


def icon_person():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.50, 0.25, 0.135, fill=WHITE)
    body = [(0.22, 0.86)] + quad_bezier((0.22, 0.86), (0.24, 0.45), (0.50, 0.45), 32)
    body += quad_bezier((0.50, 0.45), (0.76, 0.45), (0.78, 0.86), 32)
    d.polygon(pts(body), fill=WHITE)
    return img


def icon_pet():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.42, 0.36, 0.15, fill=WHITE)
    d.polygon(pts([(0.28, 0.31), (0.26, 0.14), (0.40, 0.23)]), fill=WHITE)
    d.polygon(pts([(0.56, 0.31), (0.58, 0.14), (0.44, 0.23)]), fill=WHITE)
    body = [(0.26, 0.84)] + cubic_bezier((0.26, 0.84), (0.24, 0.56), (0.34, 0.47), (0.46, 0.47), 24)
    body += cubic_bezier((0.46, 0.47), (0.64, 0.48), (0.68, 0.66), (0.66, 0.84), 24)
    d.polygon(pts(body), fill=WHITE)
    tail = cubic_bezier((0.63, 0.76), (0.82, 0.76), (0.86, 0.54), (0.76, 0.44), 32)
    stroke_poly(d, tail, 0.072, fill=SOFT)
    return img


def icon_bird():
    img = canvas()
    d = ImageDraw.Draw(img)
    body = []
    body += cubic_bezier((0.12, 0.78), (0.28, 0.48), (0.50, 0.28), (0.72, 0.30), 28)
    body += cubic_bezier((0.72, 0.30), (0.80, 0.36), (0.74, 0.58), (0.54, 0.72), 28)
    body += cubic_bezier((0.54, 0.72), (0.36, 0.78), (0.22, 0.82), (0.12, 0.78), 20)
    d.polygon(pts(body), fill=WHITE)
    circle(d, 0.69, 0.32, 0.11, fill=WHITE)
    d.polygon(pts([(0.77, 0.29), (0.90, 0.34), (0.77, 0.39)]), fill=SOFT)
    wing = cubic_bezier((0.35, 0.52), (0.31, 0.23), (0.52, 0.15), (0.60, 0.38), 28)
    d.polygon(pts(wing + [(0.48, 0.56)]), fill=SOFT)
    return subtract_mask(img, lambda md: circle(md, 0.72, 0.31, 0.025, fill=255))


def icon_sun():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.50, 0.50, 0.21, fill=WHITE)
    for k in range(8):
        a = math.radians(k * 45.0)
        p0 = (0.50 + 0.30 * math.cos(a), 0.50 + 0.30 * math.sin(a))
        p1 = (0.50 + 0.40 * math.cos(a), 0.50 + 0.40 * math.sin(a))
        stroke_poly(d, [p0, p1], 0.064, fill=WHITE if k % 2 == 0 else SOFT)
    return img


def icon_moon():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.48, 0.52, 0.34, fill=WHITE)
    img = subtract_mask(img, lambda md: circle(md, 0.63, 0.41, 0.28, fill=255))
    d = ImageDraw.Draw(img)
    for cx, cy, r in [(0.74, 0.24, 0.055), (0.82, 0.40, 0.036)]:
        star = [(cx, cy - r), (cx + r * 0.35, cy - r * 0.35), (cx + r, cy), (cx + r * 0.35, cy + r * 0.35), (cx, cy + r), (cx - r * 0.35, cy + r * 0.35), (cx - r, cy), (cx - r * 0.35, cy - r * 0.35)]
        d.polygon(pts(star), fill=SOFT)
    return img


def draw_cloud(d, y_off=0.0, scale=1.0, fill=WHITE):
    cx, cy = 0.50, 0.55 + y_off
    circle(d, cx - 0.21 * scale, cy + 0.03 * scale, 0.16 * scale, fill=fill)
    circle(d, cx - 0.04 * scale, cy - 0.08 * scale, 0.21 * scale, fill=fill)
    circle(d, cx + 0.18 * scale, cy - 0.01 * scale, 0.17 * scale, fill=fill)
    round_rect(d, cx - 0.23 * scale, cy - 0.02 * scale, cx + 0.22 * scale, cy + 0.19 * scale, 0.06 * scale, fill=fill)


def icon_cloud():
    img = canvas()
    d = ImageDraw.Draw(img)
    draw_cloud(d, y_off=0.0, scale=1.05, fill=WHITE)
    return img


def icon_rain():
    img = canvas()
    d = ImageDraw.Draw(img)
    draw_cloud(d, y_off=-0.13, scale=0.92, fill=WHITE)
    for ox in (0.31, 0.50, 0.69):
        stroke_poly(d, [(ox + 0.03, 0.68), (ox - 0.04, 0.85)], 0.058, fill=SOFT)
    return img


def icon_snow():
    img = canvas()
    d = ImageDraw.Draw(img)
    for k in range(6):
        a = math.radians(k * 60.0)
        ca, sa = math.cos(a), math.sin(a)
        p1 = (0.50 + 0.38 * ca, 0.50 + 0.38 * sa)
        stroke_poly(d, [(0.50, 0.50), p1], 0.054, fill=WHITE)
        for sign in (-1, 1):
            b = a + sign * math.radians(48.0)
            base = (0.50 + 0.23 * ca, 0.50 + 0.23 * sa)
            tip = (base[0] + 0.11 * math.cos(b), base[1] + 0.11 * math.sin(b))
            stroke_poly(d, [base, tip], 0.044, fill=SOFT)
    circle(d, 0.50, 0.50, 0.072, fill=WHITE)
    return img


def icon_wind():
    img = canvas()
    d = ImageDraw.Draw(img)
    stroke_poly(d, [(0.14, 0.38), (0.64, 0.38)], 0.064, fill=WHITE)
    stroke_arc(d, 0.64, 0.28, 0.10, -110, 90, 0.064, fill=WHITE)
    stroke_poly(d, [(0.12, 0.54), (0.76, 0.54)], 0.064, fill=WHITE)
    stroke_arc(d, 0.76, 0.44, 0.10, -110, 90, 0.064, fill=WHITE)
    stroke_poly(d, [(0.20, 0.70), (0.58, 0.70)], 0.060, fill=SOFT)
    stroke_arc(d, 0.58, 0.79, 0.09, -90, 110, 0.060, fill=SOFT)
    return img


def icon_settings():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.50, 0.50, 0.30, fill=WHITE)
    for k in range(8):
        a = math.radians(k * 45.0)
        p0 = (0.50 + 0.24 * math.cos(a), 0.50 + 0.24 * math.sin(a))
        p1 = (0.50 + 0.37 * math.cos(a), 0.50 + 0.37 * math.sin(a))
        stroke_poly(d, [p0, p1], 0.125, fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.50, 0.50, 0.145, fill=255))


def icon_audio():
    img = canvas()
    d = ImageDraw.Draw(img)
    round_rect(d, 0.14, 0.38, 0.34, 0.62, 0.04, fill=WHITE)
    cone = [(0.28, 0.38), (0.52, 0.20), (0.52, 0.80), (0.28, 0.62)]
    d.polygon(pts(cone), fill=WHITE)
    stroke_arc(d, 0.52, 0.50, 0.16, -48, 48, 0.060, fill=WHITE)
    stroke_arc(d, 0.52, 0.50, 0.29, -54, 54, 0.060, fill=SOFT)
    return img


def icon_camera():
    img = canvas()
    d = ImageDraw.Draw(img)
    round_rect(d, 0.12, 0.30, 0.88, 0.80, 0.08, fill=WHITE)
    bump = [(0.32, 0.32), (0.38, 0.20), (0.62, 0.20), (0.68, 0.32)]
    d.polygon(pts(bump), fill=WHITE)
    round_rect(d, 0.20, 0.24, 0.29, 0.31, 0.02, fill=SOFT)
    def carve(md):
        circle(md, 0.50, 0.55, 0.17, fill=255)
        circle(md, 0.77, 0.40, 0.036, fill=255)
    img = subtract_mask(img, carve)
    d = ImageDraw.Draw(img)
    circle(d, 0.50, 0.55, 0.105, fill=SOFT)
    return img


def icon_close():
    img = canvas()
    d = ImageDraw.Draw(img)
    stroke_poly(d, [(0.24, 0.24), (0.76, 0.76)], 0.115, fill=WHITE)
    stroke_poly(d, [(0.76, 0.24), (0.24, 0.76)], 0.115, fill=WHITE)
    return img


def icon_play():
    img = canvas()
    d = ImageDraw.Draw(img)
    tri = [(0.28, 0.18), (0.80, 0.50), (0.28, 0.82)]
    d.polygon(pts(tri), fill=WHITE)
    stroke_poly(d, tri, 0.07, fill=WHITE, closed=True)
    return img


def icon_pin():
    img = canvas()
    d = ImageDraw.Draw(img)
    pin = []
    pin += cubic_bezier((0.50, 0.89), (0.26, 0.62), (0.21, 0.50), (0.21, 0.38), 32)
    pin += cubic_bezier((0.21, 0.38), (0.21, 0.21), (0.34, 0.11), (0.50, 0.11), 28)
    pin += cubic_bezier((0.50, 0.11), (0.66, 0.11), (0.79, 0.21), (0.79, 0.38), 28)
    pin += cubic_bezier((0.79, 0.38), (0.79, 0.50), (0.74, 0.62), (0.50, 0.89), 32)
    d.polygon(pts(pin), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.50, 0.38, 0.125, fill=255))


def icon_build():
    img = canvas()
    d = ImageDraw.Draw(img)
    house = [(0.16, 0.46), (0.50, 0.15), (0.84, 0.46), (0.80, 0.46), (0.80, 0.84), (0.20, 0.84), (0.20, 0.46)]
    d.polygon(pts(house), fill=WHITE)
    return subtract_mask(img, lambda md: round_rect(md, 0.41, 0.56, 0.59, 0.84, 0.03, fill=255))


def icon_back():
    img = canvas()
    d = ImageDraw.Draw(img)
    stroke_poly(d, [(0.62, 0.20), (0.30, 0.50), (0.62, 0.80)], 0.11, fill=WHITE)
    return img


def icon_load():
    img = canvas()
    d = ImageDraw.Draw(img)
    tab = [(0.14, 0.24), (0.42, 0.24), (0.50, 0.34), (0.86, 0.34), (0.86, 0.80), (0.14, 0.80)]
    d.polygon(pts(tab), fill=WHITE)
    round_rect(d, 0.14, 0.34, 0.86, 0.80, 0.06, fill=WHITE)
    round_rect(d, 0.14, 0.42, 0.86, 0.80, 0.06, fill=SOFT)
    return img


def icon_search():
    img = canvas()
    d = ImageDraw.Draw(img)
    circle(d, 0.43, 0.43, 0.28, fill=WHITE)
    img = subtract_mask(img, lambda md: circle(md, 0.43, 0.43, 0.18, fill=255))
    d = ImageDraw.Draw(img)
    stroke_poly(d, [(0.62, 0.62), (0.84, 0.84)], 0.105, fill=WHITE)
    return img


def icon_quit():
    img = canvas()
    d = ImageDraw.Draw(img)
    stroke_arc(d, 0.50, 0.53, 0.31, -50, 230, 0.095, fill=WHITE)
    stroke_poly(d, [(0.50, 0.16), (0.50, 0.50)], 0.095, fill=WHITE)
    return img


def icon_pick():
    img = canvas()
    d = ImageDraw.Draw(img)
    stroke_poly(d, [(0.30, 0.38), (0.50, 0.20), (0.70, 0.38)], 0.088, fill=WHITE)
    stroke_poly(d, [(0.30, 0.62), (0.50, 0.80), (0.70, 0.62)], 0.088, fill=SOFT)
    return img


def icon_species_red_fox():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = []
    tail += cubic_bezier((0.36, 0.56), (0.22, 0.56), (0.09, 0.64), (0.08, 0.77), 24)
    tail += cubic_bezier((0.08, 0.77), (0.14, 0.82), (0.26, 0.76), (0.37, 0.64), 24)
    d.polygon(pts(tail), fill=WHITE)
    body = []
    body += cubic_bezier((0.34, 0.54), (0.44, 0.48), (0.54, 0.46), (0.64, 0.42), 24)
    body += [(0.64, 0.31), (0.68, 0.22), (0.71, 0.31), (0.74, 0.23), (0.76, 0.33)]
    body += [(0.86, 0.41), (0.85, 0.44), (0.75, 0.47)]
    body += cubic_bezier((0.75, 0.47), (0.73, 0.54), (0.69, 0.60), (0.66, 0.64), 20)
    body += [(0.68, 0.84), (0.63, 0.84), (0.60, 0.64), (0.57, 0.84), (0.53, 0.84), (0.54, 0.63)]
    body += cubic_bezier((0.54, 0.63), (0.48, 0.62), (0.43, 0.62), (0.39, 0.64), 16)
    body += [(0.42, 0.84), (0.37, 0.84), (0.34, 0.67), (0.31, 0.84), (0.27, 0.84), (0.30, 0.62)]
    body += cubic_bezier((0.30, 0.62), (0.31, 0.57), (0.32, 0.55), (0.34, 0.54), 12)
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.75, 0.38, 0.015, fill=255))


def icon_species_raccoon():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = []
    tail += cubic_bezier((0.31, 0.53), (0.20, 0.52), (0.10, 0.59), (0.09, 0.69), 20)
    tail += cubic_bezier((0.09, 0.69), (0.13, 0.74), (0.24, 0.70), (0.33, 0.63), 20)
    d.polygon(pts(tail), fill=WHITE)
    body = []
    body += cubic_bezier((0.31, 0.53), (0.40, 0.36), (0.56, 0.36), (0.66, 0.44), 28)
    body += [(0.68, 0.36), (0.72, 0.31), (0.75, 0.38), (0.78, 0.33), (0.80, 0.41)]
    body += [(0.88, 0.49), (0.86, 0.53), (0.76, 0.55)]
    body += cubic_bezier((0.76, 0.55), (0.73, 0.61), (0.68, 0.65), (0.65, 0.67), 16)
    body += [(0.66, 0.83), (0.60, 0.83), (0.58, 0.68), (0.55, 0.83), (0.50, 0.83), (0.51, 0.67)]
    body += cubic_bezier((0.51, 0.67), (0.45, 0.68), (0.41, 0.68), (0.38, 0.68), 12)
    body += [(0.39, 0.83), (0.33, 0.83), (0.31, 0.68), (0.28, 0.83), (0.23, 0.83), (0.27, 0.61)]
    d.polygon(pts(body), fill=WHITE)
    def carve(md):
        for rx in (0.15, 0.21, 0.27):
            stroke_poly(md, [(rx, 0.56), (rx + 0.02, 0.72)], 0.024, fill=210)
        stroke_poly(md, [(0.74, 0.43), (0.81, 0.48)], 0.032, fill=195)
    return subtract_mask(img, carve)


def icon_species_badger():
    img = canvas()
    d = ImageDraw.Draw(img)
    body = []
    body += cubic_bezier((0.18, 0.56), (0.24, 0.42), (0.46, 0.39), (0.64, 0.45), 28)
    body += [(0.68, 0.39), (0.72, 0.38), (0.75, 0.45), (0.89, 0.56), (0.88, 0.62), (0.74, 0.65)]
    body += [(0.71, 0.81), (0.64, 0.81), (0.62, 0.68), (0.58, 0.81), (0.52, 0.81), (0.53, 0.68)]
    body += [(0.36, 0.69), (0.36, 0.81), (0.29, 0.81), (0.27, 0.69), (0.23, 0.81), (0.17, 0.81), (0.18, 0.66)]
    body += [(0.11, 0.64), (0.12, 0.57)]
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: stroke_poly(md, [(0.68, 0.45), (0.84, 0.57)], 0.038, fill=210))


def icon_species_hedgehog():
    img = canvas()
    d = ImageDraw.Draw(img)
    pts_arc = []
    steps = 17
    for i in range(steps):
        t = i / (steps - 1)
        ang = math.radians(175.0 - t * 142.0)
        r = 0.285 if i % 2 == 1 else 0.245
        pts_arc.append((0.46 + r * 1.05 * math.cos(ang), 0.66 - r * 1.15 * math.sin(ang)))
    pts_arc += [(0.73, 0.47), (0.76, 0.53), (0.88, 0.65), (0.86, 0.70), (0.73, 0.74)]
    pts_arc += [(0.68, 0.81), (0.62, 0.81), (0.60, 0.76), (0.54, 0.81), (0.48, 0.81), (0.47, 0.76)]
    pts_arc += [(0.35, 0.81), (0.29, 0.81), (0.28, 0.76), (0.22, 0.81), (0.17, 0.80), (0.16, 0.70)]
    d.polygon(pts(pts_arc), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.77, 0.61, 0.017, fill=255))


def icon_species_squirrel():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = []
    tail += cubic_bezier((0.44, 0.76), (0.22, 0.76), (0.15, 0.52), (0.22, 0.30), 28)
    tail += cubic_bezier((0.22, 0.30), (0.29, 0.14), (0.49, 0.14), (0.48, 0.30), 24)
    tail += cubic_bezier((0.48, 0.30), (0.44, 0.40), (0.37, 0.46), (0.42, 0.62), 20)
    d.polygon(pts(tail), fill=WHITE)
    body = []
    body += cubic_bezier((0.42, 0.64), (0.47, 0.50), (0.56, 0.40), (0.64, 0.36), 20)
    body += [(0.64, 0.27), (0.68, 0.23), (0.71, 0.32), (0.75, 0.26), (0.76, 0.35)]
    body += cubic_bezier((0.76, 0.35), (0.83, 0.39), (0.84, 0.46), (0.76, 0.50), 16)
    body += [(0.74, 0.56), (0.80, 0.60), (0.78, 0.64), (0.70, 0.62)]
    body += cubic_bezier((0.70, 0.62), (0.72, 0.72), (0.67, 0.80), (0.62, 0.82), 16)
    body += [(0.68, 0.82), (0.68, 0.85), (0.48, 0.85), (0.44, 0.78)]
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.75, 0.40, 0.016, fill=255))


def icon_species_red_squirrel():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = []
    tail += cubic_bezier((0.44, 0.76), (0.21, 0.76), (0.14, 0.52), (0.21, 0.28), 28)
    tail += cubic_bezier((0.21, 0.28), (0.28, 0.13), (0.48, 0.13), (0.47, 0.29), 24)
    tail += cubic_bezier((0.47, 0.29), (0.43, 0.39), (0.37, 0.46), (0.42, 0.62), 20)
    d.polygon(pts(tail), fill=WHITE)
    body = []
    body += cubic_bezier((0.42, 0.64), (0.47, 0.50), (0.56, 0.40), (0.64, 0.36), 20)
    body += [(0.63, 0.21), (0.67, 0.15), (0.70, 0.28), (0.75, 0.17), (0.76, 0.34)]
    body += cubic_bezier((0.76, 0.34), (0.83, 0.39), (0.84, 0.46), (0.76, 0.50), 16)
    body += [(0.74, 0.56), (0.80, 0.60), (0.78, 0.64), (0.70, 0.62)]
    body += cubic_bezier((0.70, 0.62), (0.72, 0.72), (0.67, 0.80), (0.62, 0.82), 16)
    body += [(0.68, 0.82), (0.68, 0.85), (0.48, 0.85), (0.44, 0.78)]
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.75, 0.39, 0.016, fill=255))


def icon_species_marten():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = []
    tail += cubic_bezier((0.33, 0.55), (0.20, 0.55), (0.10, 0.63), (0.09, 0.73), 20)
    tail += cubic_bezier((0.09, 0.73), (0.15, 0.77), (0.26, 0.70), (0.35, 0.63), 20)
    d.polygon(pts(tail), fill=WHITE)
    body = []
    body += cubic_bezier((0.32, 0.54), (0.44, 0.41), (0.60, 0.41), (0.72, 0.45), 24)
    body += [(0.73, 0.37), (0.77, 0.35), (0.80, 0.42), (0.88, 0.48), (0.86, 0.53), (0.77, 0.55)]
    body += [(0.75, 0.78), (0.69, 0.78), (0.68, 0.61), (0.64, 0.78), (0.59, 0.78), (0.60, 0.59)]
    body += cubic_bezier((0.60, 0.59), (0.52, 0.59), (0.45, 0.60), (0.40, 0.63), 14)
    body += [(0.42, 0.78), (0.36, 0.78), (0.34, 0.65), (0.30, 0.78), (0.25, 0.78), (0.29, 0.60)]
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.79, 0.45, 0.015, fill=255))


def icon_species_rat():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = cubic_bezier((0.36, 0.69), (0.22, 0.76), (0.10, 0.72), (0.09, 0.59), 28)
    stroke_poly(d, tail, 0.032, fill=SOFT)
    body = []
    body += cubic_bezier((0.35, 0.66), (0.37, 0.45), (0.55, 0.42), (0.68, 0.48), 26)
    body += [(0.68, 0.40), (0.72, 0.38), (0.75, 0.46), (0.87, 0.58), (0.85, 0.63), (0.73, 0.66)]
    body += [(0.72, 0.77), (0.66, 0.77), (0.65, 0.69), (0.50, 0.70), (0.45, 0.77), (0.37, 0.77), (0.34, 0.71)]
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.77, 0.54, 0.015, fill=255))


def icon_species_skunk():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = []
    tail += cubic_bezier((0.34, 0.54), (0.17, 0.46), (0.16, 0.21), (0.34, 0.16), 24)
    tail += cubic_bezier((0.34, 0.16), (0.48, 0.16), (0.50, 0.30), (0.42, 0.44), 20)
    tail += cubic_bezier((0.42, 0.44), (0.36, 0.50), (0.36, 0.56), (0.40, 0.62), 14)
    d.polygon(pts(tail), fill=WHITE)
    body = []
    body += cubic_bezier((0.34, 0.53), (0.46, 0.46), (0.60, 0.46), (0.71, 0.50), 22)
    body += [(0.72, 0.44), (0.75, 0.44), (0.78, 0.50), (0.87, 0.57), (0.85, 0.62), (0.74, 0.65)]
    body += [(0.72, 0.81), (0.66, 0.81), (0.65, 0.68), (0.61, 0.81), (0.56, 0.81), (0.57, 0.68)]
    body += [(0.42, 0.68), (0.41, 0.81), (0.35, 0.81), (0.34, 0.68), (0.29, 0.81), (0.24, 0.81), (0.28, 0.60)]
    d.polygon(pts(body), fill=WHITE)
    def carve(md):
        stripe = cubic_bezier((0.38, 0.22), (0.26, 0.26), (0.25, 0.42), (0.36, 0.50), 20)
        stroke_poly(md, stripe, 0.036, fill=210)
    return subtract_mask(img, carve)


def icon_species_opossum():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = cubic_bezier((0.32, 0.62), (0.18, 0.66), (0.10, 0.60), (0.11, 0.47), 24)
    stroke_poly(d, tail, 0.030, fill=SOFT)
    body = []
    body += cubic_bezier((0.30, 0.58), (0.38, 0.42), (0.56, 0.42), (0.67, 0.48), 24)
    body += [(0.68, 0.39), (0.72, 0.37), (0.75, 0.46), (0.89, 0.56), (0.87, 0.61), (0.73, 0.64)]
    body += [(0.70, 0.80), (0.64, 0.80), (0.63, 0.67), (0.59, 0.80), (0.54, 0.80), (0.55, 0.67)]
    body += [(0.39, 0.67), (0.38, 0.80), (0.32, 0.80), (0.31, 0.66), (0.27, 0.62)]
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.77, 0.53, 0.015, fill=255))


def icon_species_possum():
    img = canvas()
    d = ImageDraw.Draw(img)
    tail = cubic_bezier((0.34, 0.59), (0.18, 0.62), (0.09, 0.52), (0.14, 0.40), 24)
    stroke_poly(d, tail, 0.054, fill=WHITE)
    body = []
    body += cubic_bezier((0.33, 0.56), (0.42, 0.41), (0.58, 0.41), (0.68, 0.46), 24)
    body += [(0.67, 0.34), (0.71, 0.29), (0.75, 0.39), (0.79, 0.33), (0.80, 0.43)]
    body += [(0.87, 0.50), (0.85, 0.55), (0.74, 0.58)]
    body += [(0.71, 0.79), (0.65, 0.79), (0.64, 0.64), (0.60, 0.79), (0.55, 0.79), (0.56, 0.64)]
    body += [(0.41, 0.64), (0.40, 0.79), (0.34, 0.79), (0.32, 0.63)]
    d.polygon(pts(body), fill=WHITE)
    return subtract_mask(img, lambda md: circle(md, 0.78, 0.47, 0.015, fill=255))


ICONS = {
    "health": icon_health,
    "stamina": icon_stamina,
    "hunger": icon_hunger,
    "thirst": icon_thirst,
    "stealth": icon_stealth,
    "noise": icon_noise,
    "scent": icon_scent,
    "paw": icon_paw,
    "den": icon_den,
    "crown": icon_crown,
    "sword": icon_sword,
    "shield": icon_shield,
    "quest": icon_quest,
    "ally": icon_ally,
    "food": icon_food,
    "bedding": icon_bedding,
    "map": icon_map,
    "compass": icon_compass,
    "door": icon_door,
    "drain": icon_drain,
    "tree": icon_tree,
    "car": icon_car,
    "person": icon_person,
    "pet": icon_pet,
    "bird": icon_bird,
    "sun": icon_sun,
    "moon": icon_moon,
    "cloud": icon_cloud,
    "rain": icon_rain,
    "snow": icon_snow,
    "wind": icon_wind,
    "settings": icon_settings,
    "audio": icon_audio,
    "camera": icon_camera,
    "close": icon_close,
    "play": icon_play,
    "pin": icon_pin,
    "build": icon_build,
    "back": icon_back,
    "load": icon_load,
    "search": icon_search,
    "quit": icon_quit,
    "pick": icon_pick,
    "species_red_fox": icon_species_red_fox,
    "species_raccoon": icon_species_raccoon,
    "species_badger": icon_species_badger,
    "species_hedgehog": icon_species_hedgehog,
    "species_squirrel": icon_species_squirrel,
    "species_red_squirrel": icon_species_red_squirrel,
    "species_marten": icon_species_marten,
    "species_rat": icon_species_rat,
    "species_skunk": icon_species_skunk,
    "species_opossum": icon_species_opossum,
    "species_possum": icon_species_possum,
}


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    total_bytes = 0
    for name, fn in ICONS.items():
        hi = fn()
        lo = hi.resize((OUT_SZ, OUT_SZ), resample=Image.Resampling.LANCZOS)
        arr = np.array(lo, dtype=np.uint8)
        nz = int(np.count_nonzero(arr[..., 3] > 20))
        if nz < 400 or nz > OUT_SZ * OUT_SZ * 0.92:
            raise RuntimeError(f"unexpected icon coverage for {name}: {nz}")
        out_path = OUT_DIR / f"{name}.png"
        lo.save(out_path, format="PNG", optimize=True)
        total_bytes += out_path.stat().st_size
    print(f"OK generated {len(ICONS)} icons ({total_bytes / 1024:.1f} KB)")


if __name__ == "__main__":
    main()
