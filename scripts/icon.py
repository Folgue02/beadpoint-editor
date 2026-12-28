#!/usr/bin/env python3
"""Draws the app's icon, an arrow of fuse beads on a pegboard, into every file that holds it.

Needs rsvg-convert, from librsvg: python3 scripts/icon.py [folder]
"""
import pathlib, struct, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SIZES = [16, 24, 32, 48, 64, 128, 256]

# X is an outline bead, o one inside.
ARROW = """
X.........
XX........
XoX.......
XooX......
XoooX.....
XooooX....
XoooooX...
XooooooX..
XoooooooX.
XooooXXXXX
XoXooX....
XX.XooX...
X..XooX...
....XX....
""".split()
# Fewer beads for small sizes, where the others would blur into each other.
SMALL_ARROW = """
X......
XX.....
XoX....
XooX...
XoooX..
XooooX.
XoooXXX
XXoX...
X.XoX..
...X...
""".split()

DEFS = """<defs>
<linearGradient id="board" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#33383d"/><stop offset="1" stop-color="#17191b"/></linearGradient>
<linearGradient id="X" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#5fe6cd"/><stop offset="1" stop-color="#1c9c86"/></linearGradient>
<linearGradient id="o" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#e3dccb"/></linearGradient>
</defs>"""
HOLE = {"X": "#0c5548", "o": "#a89f8b"}


def svg(size, body):
    head = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}">'
    return "\n".join([head, DEFS, *body, "</svg>"])


def large():
    """For 128 pixels and up, drawn on 512."""
    pitch, count = 27, 16
    start = (512 - pitch * (count - 1)) / 2
    body = [
        '<rect x="16" y="16" width="480" height="480" rx="104" fill="url(#board)" stroke="#0b0c0d" stroke-width="4"/>',
        '<rect x="21" y="21" width="470" height="470" rx="99" fill="none" stroke="#fff" stroke-opacity=".12" stroke-width="3"/>',
    ]
    for row in range(count):
        for column in range(count):
            x, y = start + column * pitch, start + row * pitch
            i, j = column - 3, row - 1
            on_arrow = 0 <= j < len(ARROW) and 0 <= i < len(ARROW[0])
            bead = ARROW[j][i] if on_arrow else "."
            if bead != ".":
                body += [
                    f'<circle cx="{x}" cy="{y + 3}" r="13.6" fill="#000" fill-opacity=".35"/>',
                    f'<circle cx="{x}" cy="{y}" r="13.4" fill="url(#{bead})"/>',
                    f'<circle cx="{x}" cy="{y}" r="4.8" fill="{HOLE[bead]}"/>',
                    f'<path d="M{x - 9} {y - 2}A9.2 9.2 0 0 1 {x - 2} {y - 9}" fill="none" stroke="#fff" stroke-opacity=".75" stroke-width="2.4" stroke-linecap="round"/>',
                ]
            elif not (row in (0, count - 1) and column in (0, count - 1)):
                body.append(f'<circle cx="{x}" cy="{y}" r="3.6" fill="#fff" fill-opacity=".1"/>')
    return svg(512, body)


def small(size):
    """Beads as wide as a whole number of pixels, which keeps them sharp."""
    pitch = {16: 1, 24: 2, 32: 2, 48: 4, 64: 5}[size]
    left = (size - pitch * len(SMALL_ARROW[0])) // 2
    top = (size - pitch * len(SMALL_ARROW)) // 2
    body = [f'<rect width="{size}" height="{size}" rx="{size * 0.21}" fill="url(#board)"/>']
    for j, line in enumerate(SMALL_ARROW):
        for i, bead in enumerate(line):
            if bead == ".":
                continue
            x, y = left + i * pitch, top + j * pitch
            if pitch < 4:
                color = {"X": "#35c7ae", "o": "#f6f2e9"}[bead]
                body.append(f'<rect x="{x}" y="{y}" width="{pitch}" height="{pitch}" fill="{color}"/>')
            else:
                x, y = x + pitch / 2, y + pitch / 2
                body.append(f'<circle cx="{x}" cy="{y}" r="{pitch / 2}" fill="url(#{bead})"/>')
                body.append(f'<circle cx="{x}" cy="{y}" r="{pitch * 0.17}" fill="{HOLE[bead]}"/>')
    return svg(size, body)


def render(size):
    drawing = large() if size >= 128 else small(size)
    command = ["rsvg-convert", "-w", str(size), "-h", str(size)]
    return subprocess.run(command, input=drawing.encode(), stdout=subprocess.PIPE, check=True).stdout


def entry(size, png):
    # 0 stands for 256.
    return struct.pack("<BBBBHHI", size % 256, size % 256, 0, 0, 1, 32, len(png))


def ico(images):
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size, png in images:
        out += entry(size, png) + struct.pack("<I", offset)
        offset += len(png)
    return out + b"".join(png for _, png in images)


def res(images):
    """What `rc /fo app.res app.rc` makes, so that no Windows is needed."""

    def resource(kind, name, flags, data, language=0x409):
        head = struct.pack("<IIHHHHIHHII", len(data), 32, 0xFFFF, kind, 0xFFFF, name, 0, flags, language, 0, 0)
        return head + data + bytes(-len(data) % 4)

    icon, group = 3, 14
    out = resource(0, 0, 0, b"", 0)
    listing = struct.pack("<HHH", 0, 1, len(images))
    for number, (size, png) in enumerate(images, 1):
        out += resource(icon, number, 0x1010, png)
        listing += entry(size, png) + struct.pack("<H", number)
    return out + resource(group, 1, 0x1030, listing)


def main():
    folder = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "assets"
    images = [(size, render(size)) for size in SIZES]
    # Linux menus take the size they need, and the drawing for any other.
    (folder / "icons").mkdir(exist_ok=True)
    for size, png in images:
        (folder / "icons" / f"{size}.png").write_bytes(png)
    (folder / "icon.svg").write_text(large() + "\n")
    (folder / "icon.png").write_bytes(images[-1][1])
    (folder / "icon.ico").write_bytes(ico(images))
    (folder / "app.res").write_bytes(res(images))


if __name__ == "__main__":
    main()
