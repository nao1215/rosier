"""Draws rosier's icon: a glass disc, a camera leaning left and a photo
leaning right over it. Drawn at 4x and scaled down for clean edges.

    python3 packaging/icon.py crates/rosier/assets/rosier-1024.png crates/rosier/assets/rosier.ico

Needs Pillow."""
import sys
from PIL import Image, ImageDraw, ImageFilter

SS = 4
N = 1024 * SS
png_out, ico_out = sys.argv[1], sys.argv[2]

P = dict(
    top=(58, 120, 128), bot=(24, 58, 66), cam=(240, 242, 240), camd=(204, 212, 210),
    lens=(26, 36, 40), ring=(110, 140, 140), sky=(150, 190, 220), hill=(48, 92, 70),
    hill2=(84, 130, 92), sun=(244, 190, 84),
)


def s(v):
    return int(v * SS)


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


img = Image.new("RGBA", (N, N), (0, 0, 0, 0))

# Disc: vertical gradient, masked to a circle, with a soft drop shadow.
cx = cy = N // 2
r = s(452)
shadow = Image.new("RGBA", (N, N), (0, 0, 0, 0))
ImageDraw.Draw(shadow).ellipse((cx - r, cy - r + s(18), cx + r, cy + r + s(18)), fill=(0, 0, 0, 110))
shadow = shadow.filter(ImageFilter.GaussianBlur(s(18)))
img.alpha_composite(shadow)

grad = Image.new("RGBA", (N, N))
gd = ImageDraw.Draw(grad)
for y in range(N):
    gd.line((0, y, N, y), fill=lerp(P["top"], P["bot"], y / N) + (255,))
mask = Image.new("L", (N, N), 0)
ImageDraw.Draw(mask).ellipse((cx - r, cy - r, cx + r, cy + r), fill=255)
img.paste(grad, (0, 0), mask)

# Glass: a pale upper half-sheen and a thin bright rim.
sheen = Image.new("RGBA", (N, N), (0, 0, 0, 0))
sd = ImageDraw.Draw(sheen)
sd.ellipse((cx - r + s(26), cy - r + s(20), cx + r - s(26), cy + s(40)), fill=(255, 255, 255, 30))
sheen.putalpha(Image.composite(sheen.getchannel("A"), Image.new("L", (N, N), 0), mask))
img.alpha_composite(sheen)
d = ImageDraw.Draw(img)
d.ellipse((cx - r, cy - r, cx + r, cy + r), outline=(255, 255, 255, 90), width=s(5))
d.ellipse((cx - r + s(10), cy - r + s(10), cx + r - s(10), cy + r - s(10)), outline=(255, 255, 255, 22), width=s(3))


def layer_shadow(layer, dy=14, blur=14, alpha=90):
    a = layer.getchannel("A").point(lambda v: v * alpha // 255)
    sh = Image.new("RGBA", layer.size, (0, 0, 0, 0))
    sh.putalpha(a)
    sh = sh.filter(ImageFilter.GaussianBlur(s(blur)))
    out = Image.new("RGBA", layer.size, (0, 0, 0, 0))
    out.alpha_composite(sh, (0, s(dy)))
    return out


# Camera, leaning left.
cam = Image.new("RGBA", (N, N), (0, 0, 0, 0))
c = ImageDraw.Draw(cam)
bx, by, bw, bh = s(170), s(400), s(400), s(280)
c.rounded_rectangle((bx + s(70), by - s(46), bx + s(190), by + s(20)), s(18), fill=P["camd"])  # prism hump
c.rounded_rectangle((bx + s(290), by - s(26), bx + s(350), by + s(10)), s(10), fill=P["camd"])  # shutter
c.rounded_rectangle((bx, by, bx + bw, by + bh), s(46), fill=P["cam"])
c.rectangle((bx, by + s(70), bx + bw, by + s(96)), fill=P["camd"])  # grip band
lx, ly, lr = bx + bw // 2 - s(20), by + bh // 2 + s(14), s(98)
c.ellipse((lx - lr - s(16), ly - lr - s(16), lx + lr + s(16), ly + lr + s(16)), fill=P["ring"])
c.ellipse((lx - lr, ly - lr, lx + lr, ly + lr), fill=P["lens"])
c.ellipse((lx - s(52), ly - s(52), lx + s(52), ly + s(52)), fill=lerp(P["lens"], P["ring"], 0.35))
c.ellipse((lx - s(52), ly - s(60), lx - s(16), ly - s(24)), fill=(255, 255, 255, 150))
cam = cam.rotate(14, resample=Image.BICUBIC, center=(bx + bw // 2, by + bh // 2))
img.alpha_composite(layer_shadow(cam))
img.alpha_composite(cam)

# Photo print, leaning right, over the camera's right side.
ph = Image.new("RGBA", (N, N), (0, 0, 0, 0))
p = ImageDraw.Draw(ph)
px0, py0, pw, phh = s(540), s(350), s(320), s(380)
p.rounded_rectangle((px0, py0, px0 + pw, py0 + phh), s(14), fill=(250, 250, 248))
m = s(26)
ix0, iy0, ix1, iy1 = px0 + m, py0 + m, px0 + pw - m, py0 + phh - s(96)
p.rectangle((ix0, iy0, ix1, iy1), fill=P["sky"])
p.ellipse((ix1 - s(110), iy0 + s(40), ix1 - s(50), iy0 + s(100)), fill=P["sun"])
p.polygon([(ix0, iy1), (ix0, iy1 - s(80)), (ix0 + s(110), iy1 - s(170)), (ix0 + s(200), iy1 - s(60)), (ix1, iy1 - s(110)), (ix1, iy1)], fill=P["hill2"])
p.polygon([(ix0, iy1), (ix0, iy1 - s(40)), (ix0 + s(150), iy1 - s(110)), (ix1, iy1 - s(20)), (ix1, iy1)], fill=P["hill"])
ph = ph.rotate(-12, resample=Image.BICUBIC, center=(px0 + pw // 2, py0 + phh // 2))
img.alpha_composite(layer_shadow(ph, dy=16, blur=16, alpha=110))
img.alpha_composite(ph)

icon = img.resize((1024, 1024), Image.LANCZOS)
icon.save(png_out)
icon.save(ico_out, sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
