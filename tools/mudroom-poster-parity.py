#!/usr/bin/env python3
"""Compare Mudroom's bitmap big-poster page with the renderer's static big-poster reference view.

Both captures use the same deterministic event JSON (with a 4:3 test photo) at 640 x 480:
  * menu capture:     --menu mudroom --shot menu.bmp   (OMC_POSTER_PARITY_FILE)
  * renderer capture: --replay <file>                  (OMC_POSTER_PARITY_FILE + OMC_PARITY_SHOT)
The inner poster sheet region (stage x=303..620, y=18..462: 12 px inside the sheet edge, skipping the transparent
tape/backdrop border and the menu watermark) is diffed pixel by pixel. A non-zero exit means the views drifted
apart beyond the tolerance. The cropped menu, renderer and diff images are kept in --out-dir.
"""
import argparse
import base64
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

POSTER_X, POSTER_Y = 291, 8
POSTER_SCALE = 464.0 / 310.0
POSTER_W, POSTER_H = 228, 310
POSTER_EDGE = 12
CROP = (POSTER_X + POSTER_EDGE, POSTER_Y + 10, POSTER_X + round(POSTER_W * POSTER_SCALE) - POSTER_EDGE, POSTER_Y + round(POSTER_H * POSTER_SCALE) - 10)


def png_chunk(kind, data):
    c = zlib.crc32(kind + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", c)


def test_photo_png(w=480, h=360):
    """A 4:3 test card: coloured quadrants, bars and a centered truck-like block (makes crops obvious)."""
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            if x < 40 or x >= w - 40 or y < 28 or y >= h - 28:
                r, g, b = 250, 205, 30
            elif x < w // 2 and y < h // 2:
                r, g, b = 70, 140, 205
            elif x >= w // 2 and y < h // 2:
                r, g, b = 235, 120, 40
            elif x < w // 2:
                r, g, b = 80, 130, 70
            else:
                r, g, b = 130, 95, 60
            if (x // 24 + y // 24) % 2 == 0:
                r, g, b = min(255, r + 12), min(255, g + 12), min(255, b + 12)
            if 175 <= x < 305 and 205 <= y < 260:
                r, g, b = 25, 25, 32
            if 205 <= x < 265 and 175 <= y < 210:
                r, g, b = 25, 25, 32
            rows += bytes((r, g, b))
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", ihdr) + png_chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + png_chunk(b"IEND", b"")
    return "data:image/png;base64," + base64.b64encode(png).decode()


def make_event(photo):
    def racer(rid, name, best, wheels, shot=None, image=None):
        r = {"id": rid, "name": name, "bestMs": best, "wheelsLost": wheels, "attempts": 2, "mine": False}
        if shot:
            r["shot"] = shot
        if image:
            r["shotImage"] = image
        return r
    return {
        "id": "parity-poster", "slug": "parity-poster", "title": "PARITY POSTER",
        "hostId": "sam", "hostName": "Sam",
        "rules": {"slots": 8, "attempts": 3, "laps": 2, "track": "SCRAPYARD RUN", "trackFile": "JUNK.SIT", "ghost": "soft", "condition": "CLEAR"},
        "photo": {"pos": 0.62, "cam": 0, "condition": "CLEAR"},
        "racers": [
            racer("sam", "Sam", 101200, 1, {"pos": 0.62, "cam": 0, "condition": "CLEAR"}, photo),
            racer("rabbit", "Rabbit", 100550, 0, {"pos": 0.5, "cam": 1, "condition": "CLEAR"}, photo),
            racer("priya", "Priya", 99950, 0, {"pos": 0.4, "cam": 2, "condition": "DUSK"}),
            racer("tex", "Tex", 102300, 2, {"pos": 0.7, "cam": 0, "condition": "STORM"}, photo),
        ],
        "createdMs": 1000000, "local": False, "photoImage": photo,
    }


def read_bmp(path):
    data = open(path, "rb").read()
    if data[:2] != b"BM":
        raise SystemExit(f"{path}: not a BMP")
    off = struct.unpack_from("<I", data, 10)[0]
    w, h = struct.unpack_from("<ii", data, 18)
    bpp = struct.unpack_from("<H", data, 28)[0]
    if bpp != 24:
        raise SystemExit(f"{path}: unsupported BMP depth {bpp}")
    top_down = h < 0
    h = abs(h)
    stride = (w * 3 + 3) // 4 * 4
    out = bytearray(w * h * 3)
    for y in range(h):
        src = y if top_down else h - 1 - y
        row = data[off + src * stride: off + src * stride + w * 3]
        out[y * w * 3:(y + 1) * w * 3] = row
    return w, h, out  # RGB (BMP stores BGR)


def write_bmp(path, w, h, rgb):
    stride = (w * 3 + 3) // 4 * 4
    body = bytearray()
    for y in range(h - 1, -1, -1):
        row = rgb[y * w * 3:(y + 1) * w * 3]
        body += row + b"\0" * (stride - len(row))
    size = 54 + len(body)
    hdr = b"BM" + struct.pack("<IHHI", size, 0, 0, 54) + struct.pack("<IiiHHIIiiII", 40, w, h, 1, 24, 0, len(body), 2835, 2835, 0, 0)
    open(path, "wb").write(hdr + body)


def crop(rgb, w, box):
    x0, y0, x1, y1 = box
    cw, ch = x1 - x0, y1 - y0
    out = bytearray(cw * ch * 3)
    for y in range(ch):
        src = ((y0 + y) * w + x0) * 3
        out[y * cw * 3:(y + 1) * cw * 3] = rgb[src: src + cw * 3]
    return cw, ch, out


def run(cmd, env, cwd):
    p = subprocess.run(cmd, env=env, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=120)
    if p.returncode != 0:
        print(p.stdout)
        print(p.stderr, file=sys.stderr)
        raise SystemExit(f"command failed ({p.returncode}): {' '.join(cmd)}")
    return p


def main():
    here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=os.path.join(here, "target/debug/openmetalcrush"))
    ap.add_argument("--install", default="/Users/agents/mtm2-dev/MTM2")
    ap.add_argument("--replay", default="/Users/agents/mtm2-dev/replays/crazy98 (1).rpl")
    ap.add_argument("--out-dir", default=None)
    ap.add_argument("--max-mean", type=float, default=6.5, help="max mean absolute RGB difference (0..255) in the poster crop")
    ap.add_argument("--max-changed", type=float, default=9.0, help="max percent of crop pixels differing by more than 24")
    args = ap.parse_args()
    for p in (args.exe, args.install):
        if not os.path.exists(p):
            raise SystemExit(f"missing: {p}")
    if not os.path.exists(args.replay):
        raise SystemExit(f"missing replay: {args.replay} (pass --replay <file.rpl>)")
    out_dir = args.out_dir or tempfile.mkdtemp(prefix="omc-poster-parity-")
    os.makedirs(out_dir, exist_ok=True)
    fixture = os.path.join(out_dir, "event.json")
    photo = test_photo_png()
    json.dump(make_event(photo), open(fixture, "w"))
    menu_bmp = os.path.join(out_dir, "menu.bmp")
    renderer_bmp = os.path.join(out_dir, "renderer.bmp")
    env = os.environ.copy()
    env["OMC_POSTER_PARITY_FILE"] = fixture
    # 1. Bitmap big poster page (the menus).
    run([args.exe, "--menu", "mudroom", "--install", args.install, "--hidden", "--size", "640x480", "--shot", menu_bmp], env, here)
    # 2. Static big-poster reference page in the renderer over a replay.
    env["OMC_PARITY_SHOT"] = renderer_bmp
    run([args.exe, "--replay", args.replay, "--install", args.install, "--hidden", "--size", "640x480"], env, here)
    wm, hm, rm = read_bmp(menu_bmp)
    wr, hr, rr = read_bmp(renderer_bmp)
    if (wm, hm) != (wr, hr):
        raise SystemExit(f"screenshot sizes differ: menu {wm}x{hm}, renderer {wr}x{hr}")
    if (wm, hm) != (640, 480):
        raise SystemExit(f"expected 640x480 captures, got {wm}x{hm}")
    cw = CROP[2] - CROP[0]
    ch = CROP[3] - CROP[1]
    _, _, cm = crop(rm, wm, CROP)
    _, _, cr = crop(rr, wr, CROP)
    diff = bytearray(cw * ch * 3)
    total = 0
    changed = 0
    worst = 0
    for i in range(cw * ch):
        dr = abs(cm[i * 3] - cr[i * 3])
        dg = abs(cm[i * 3 + 1] - cr[i * 3 + 1])
        db = abs(cm[i * 3 + 2] - cr[i * 3 + 2])
        d = max(dr, dg, db)
        total += dr + dg + db
        if d > 24:
            changed += 1
        worst = max(worst, d)
        diff[i * 3] = min(255, dr * 4)
        diff[i * 3 + 1] = min(255, dg * 4)
        diff[i * 3 + 2] = min(255, db * 4)
    mean = total / (cw * ch * 3)
    changed_pct = changed * 100.0 / (cw * ch)
    write_bmp(os.path.join(out_dir, "poster-menu.bmp"), cw, ch, cm)
    write_bmp(os.path.join(out_dir, "poster-renderer.bmp"), cw, ch, cr)
    write_bmp(os.path.join(out_dir, "poster-diff.bmp"), cw, ch, diff)
    ok = mean <= args.max_mean and changed_pct <= args.max_changed
    print(f"MUDROOM_POSTER_PARITY: {'ok' if ok else 'FAIL'} mean={mean:.2f}/255 changed={changed_pct:.2f}% worst={worst} crop={cw}x{ch} out={out_dir}")
    if not ok:
        print(f"tolerance: mean <= {args.max_mean}, changed <= {args.max_changed}%")
        sys.exit(1)


if __name__ == "__main__":
    main()
