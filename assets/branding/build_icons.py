"""Regenerate the OurVideo icon set from the SVG masters.

Requires Python 3.10+, Pillow 12.3.0, resvg-py 0.5.0 and MinGW windres.
Run from the repository root:
    python assets/branding/build_icons.py --object _cache/ourvideo_res_test.o
Omit --object to verify the resource without retaining a COFF object.
"""

import argparse
import io
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import xml.etree.ElementTree as ET

from PIL import Image, ImageDraw, ImageFont
from resvg_py import svg_to_bytes


ROOT = Path(__file__).resolve().parent
SIZES = (16, 24, 32, 48, 64, 128, 256)
ICNS = {b"icp4": 16, b"icp5": 32, b"icp6": 64, b"ic07": 128,
        b"ic08": 256, b"ic09": 512, b"ic10": 1024}
ENTRY = struct.Struct("<BBBBHHII")


def render(svg, n):
    # Average coverage in premultiplied RGBA, without ringing at high-contrast edges.
    side = n * (16 if n <= 64 else 4 if n <= 256 else 2)
    data = svg_to_bytes(svg_string=svg, width=side, height=side, skip_system_fonts=True)
    with Image.open(io.BytesIO(data)) as source:
        return source.convert("RGBA").resize((n, n), Image.Resampling.BOX)


def png(image):
    stream = io.BytesIO()
    image.save(stream, "PNG")
    return stream.getvalue()


def small_artwork():
    # Keep the title-bar emblem and the graphite tile independently renderable.
    svg = ET.parse(ROOT / "ourvideo-small.svg").getroot()
    for rect in svg.findall("{*}rect"):
        svg.remove(rect)
    tile = ET.parse(ROOT / "ourvideo-small.svg").getroot()
    for path in tile.findall("{*}path"):
        tile.remove(path)
    return ET.tostring(svg, encoding="unicode"), ET.tostring(tile, encoding="unicode")


def crisp_mark(emblem, n):
    # Narrow the antialiasing ramp without sharpening RGB or introducing halos.
    im = render(emblem, n)
    im.putalpha(im.getchannel("A").point(lambda a: 1.55 * (a - 127.5) + 127.5))
    return im


def project_16():
    # Pixel-aligned timeline and a single silver keyframe at 100% Windows scaling.
    im = Image.new("RGBA", (16, 16))
    pen = ImageDraw.Draw(im)
    pen.polygon([(2, 1), (3, 0), (10, 0), (13, 3), (13, 14),
                 (12, 15), (3, 15), (2, 14)], fill="#1C2430", outline="#728299")
    pen.polygon([(11, 1), (13, 3), (11, 3)], fill="#E6EDF7")
    colors = {"S": "#F0F5FC", "K": "#FFAC19", "T": "#36E0CA"}
    motif = ("...SSS...", ".SS...S..", ".S..K....", ".S.KKK.T.",
             "....K..T.", ".TT...TT.", "...TTT...")
    for y, row in enumerate(motif, 2):
        for x, bit in enumerate(row, 3):
            if bit in colors:
                pen.point((x, y), colors[bit])
    pen.rounded_rectangle((1, 11, 14, 13), radius=1, fill="#FFAC19")
    pen.polygon([(10, 10), (12, 12), (10, 14), (8, 12)], fill="#101318")
    pen.point((10, 12), fill="#F0F5FC")
    return im


def project_icon(project, n):
    if n == 16:
        return project_16()
    if n >= 48:
        return render(project, n)
    # Replace only the badge lettering with pixel-fitted outlines.
    doc = ET.fromstring(project)
    doc.remove(doc.find("{*}g[@id='suffix']"))
    im = render(ET.tostring(doc, encoding="unicode"), n)
    rows = {
        24: ("...11..1...1", "..1..1.1...1", "..1..1..1.1.",
             "..1..1..1.1.", "1..11....1.."),
        32: ("....111..11...11", "...11.11.11...11", "...11.11..11.11.",
             "...11.11..11.11.", "11.11.11...111..", "11..111....111.."),
    }[n]
    x0, y0 = (6, 16) if n == 24 else (8, 21)
    pen = ImageDraw.Draw(im)
    for y, row in enumerate(rows, y0):
        for x, bit in enumerate(row, x0):
            if bit == "1":
                pen.point((x, y), "#101318")
    return im


def write_ico(name, frames):
    # Pack each authored layer directly. Automatic ICO export resamples small masters.
    offset = 6 + ENTRY.size * len(SIZES)
    directory = bytearray(struct.pack("<HHH", 0, 1, len(SIZES)))
    payload = bytearray()
    for n in SIZES:
        data = png(frames[n])
        directory += ENTRY.pack(n % 256, n % 256, 0, 0, 1, 32, len(data), offset)
        payload += data
        offset += len(data)
    path = ROOT / name
    path.write_bytes(directory + payload)

    decoded = {}
    with Image.open(path) as ico:
        assert ico.format == "ICO" and ico.ico.nb_items == len(SIZES)
        assert ico.ico.sizes() == {(n, n) for n in SIZES}
        for n in SIZES:
            layer = ico.ico.getimage((n, n))
            assert layer.mode == "RGBA" and layer.size == (n, n)
            alpha = layer.getchannel("A")
            assert alpha.getextrema() == (0, 255)
            assert alpha.histogram()[255] > n * n // 3
            assert all(alpha.getpixel((x, y)) == 0 for x in (0, n-1) for y in (0, n-1))
            assert layer.tobytes() == frames[n].tobytes()
            decoded[n] = layer.copy()
    print(name, "verified RGBA", *decoded)
    return decoded


def write_icns(frames):
    chunks = bytearray()
    for code, n in ICNS.items():
        data = png(frames[n])
        chunks += struct.pack(">4sI", code, len(data) + 8) + data
    path = ROOT / "ourvideo.icns"
    path.write_bytes(struct.pack(">4sI", b"icns", len(chunks) + 8) + chunks)
    data = path.read_bytes()
    assert struct.unpack_from(">4sI", data) == (b"icns", len(data))
    pos = 8
    for expected, n in ICNS.items():
        code, length = struct.unpack_from(">4sI", data, pos)
        assert code == expected
        with Image.open(io.BytesIO(data[pos+8:pos+length])) as layer:
            assert layer.format == "PNG" and layer.mode == "RGBA"
            assert layer.size == (n, n) and layer.tobytes() == frames[n].tobytes()
        pos += length
    assert pos == len(data)
    print(path.name, "verified PNG", *ICNS.values())


def preview(icons):
    """Use pixels read back from Windows containers, never resized source renders."""
    width, height = 1664, 1536
    sheet = Image.new("RGB", (2 * width, 2 * height))
    draw = ImageDraw.Draw(sheet)

    def font(size):
        try:
            return ImageFont.truetype("seguisb.ttf", size)
        except OSError:
            return ImageFont.load_default(size=size)

    heading, caption = font(32), font(20)
    for column, (bg, text, muted) in enumerate((
        ("#111318", "#E6EDF7", "#9EACBF"), ("#F3F4F6", "#101318", "#4F5E70")
    )):
        left = column * width
        draw.rectangle((left, 0, left + width - 1, sheet.height - 1), fill=bg)
        for row, (name, frames) in enumerate(icons.items()):
            top = row * height
            draw.text((left + 44, top + 24), name, fill=text, font=heading)
            draw.text((left + width - 44, top + 32), f"Windows    /    {bg}",
                      anchor="rt", fill=muted, font=caption)

            def place(n, x, y, scale):
                side = n * scale
                tile = frames[n]
                if scale != 1:
                    tile = tile.resize((side, side), Image.Resampling.NEAREST)
                sheet.paste(tile, (left + x - side//2, top + y - side//2), tile)
                draw.text((left + x, top + y + side//2 + 10), f"{n} px",
                          anchor="mt", fill=muted, font=caption)

            draw.text((left + 44, top + 193), "1×", fill=text, font=heading)
            for n, x in zip(SIZES, (185, 372, 559, 746, 933, 1150, 1450)):
                place(n, x, 210, 1)
            draw.line((left + 44, top + 398, left + width - 44, top + 398), fill=muted)
            draw.text((left + 44, top + 432), "4×", fill=text, font=heading)
            for n, x, y in ((16, 208, 540), (24, 344, 540), (32, 500, 540),
                            (48, 156, 800), (64, 432, 800), (128, 304, 1220),
                            (256, 1108, 954)):
                place(n, x, y, 4)
    sheet.save(ROOT / "icon-preview-sheet.png")


def verify_rc(output):
    output = output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, TMP=str(output.parent), TEMP=str(output.parent),
               TMPDIR=str(output.parent))
    subprocess.run(["windres", "-J", "rc", "-O", "coff", "-i", "ourvideo.rc",
                    "-o", str(output)], cwd=ROOT, env=env, check=True)
    data = output.read_bytes()
    assert b".rsrc" in data
    for name in ("OurVideo", "OurVideo Motion & Compositing Studio", "ourvideo.exe"):
        assert (name + "\0").encode("utf-16le") in data
    for name in ("ourvideo.ico", "ovproj.ico"):
        blob = (ROOT / name).read_bytes()
        for i in range(len(SIZES)):
            length, start = ENTRY.unpack_from(blob, 6 + i * ENTRY.size)[-2:]
            assert blob[start:start+length] in data
    print("windres verified both icon groups and VERSIONINFO:", len(data), "bytes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--object", type=Path, help="Keep the compiled resource at this path")
    args = parser.parse_args()
    master, small, project = [(ROOT / f"{name}.svg").read_text(encoding="utf-8")
                              for name in ("ourvideo", "ourvideo-small", "ovproj")]
    emblem, tile = small_artwork()
    app = {n: render(small if n <= 32 else master, n) for n in (*SIZES, 512, 1024)}
    app[16] = Image.alpha_composite(render(tile, 16), crisp_mark(emblem, 16))
    for n in (*SIZES, 1024):
        (ROOT / f"ourvideo-{n}.png").write_bytes(png(app[n]))
    topbar = render(emblem, 32)
    assert topbar.getchannel("A").getextrema() == (0, 255)
    topbar.save(ROOT / "ourvideo-topbar-32.png")
    files = {n: project_icon(project, n) for n in SIZES}
    preview({"ourvideo.ico": write_ico("ourvideo.ico", app),
             "ovproj.ico": write_ico("ovproj.ico", files)})
    write_icns(app)
    if args.object:
        verify_rc(args.object)
    else:
        with tempfile.TemporaryDirectory(dir=ROOT) as folder:
            verify_rc(Path(folder) / "ourvideo_res_test.o")


if __name__ == "__main__":
    main()
