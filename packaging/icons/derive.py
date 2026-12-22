#!/usr/bin/env python3
"""Write the icon sources and every format the packages need.

Needs `resvg` (cargo install resvg) and Pillow. The outputs are committed, so
that building a package needs neither.
"""
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

HERE = Path(__file__).parent
# A campion (Silene): five petals, each split at the tip.
PETAL = (
    "M0 -9 C-13 -20 -21 -37 -15 -44 C-10 -50 -2 -47 0 -38 "
    "C2 -47 10 -50 15 -44 C21 -37 13 -20 0 -9 Z"
)


def flower(fill: str) -> str:
    petals = "".join(
        f'<path d="{PETAL}" transform="rotate({angle})"/>' for angle in range(0, 360, 72)
    )
    return f'<g fill="{fill}">{petals}</g>'


SOURCES = {
    "silene.svg": '<svg xmlns="http://www.w3.org/2000/svg" viewBox="-64 -64 128 128">'
    '<rect x="-60" y="-60" width="120" height="120" rx="27" fill="#17453f"/>'
    f'{flower("#f3b4c6")}<circle r="6.5" fill="#fbf3e4"/></svg>\n',
    # One colour, for a menu bar that tints it.
    "silene-mono.svg": '<svg xmlns="http://www.w3.org/2000/svg" viewBox="-52 -52 104 104">'
    f'{flower("#000")}</svg>\n',
}


def render(source: str, size: int) -> Image.Image:
    with tempfile.NamedTemporaryFile(suffix=".png") as out:
        subprocess.run(
            ["resvg", "-w", str(size), "-h", str(size), str(HERE / source), out.name], check=True
        )
        return Image.open(out.name).convert("RGBA").copy()


for name, text in SOURCES.items():
    (HERE / name).write_text(text)

large = render("silene.svg", 1024)
sizes = [16, 24, 32, 48, 64, 128, 256]
images = {size: render("silene.svg", size) for size in sizes}
images[256].save(HERE / "silene.ico", sizes=[(s, s) for s in sizes], append_images=list(images.values()))
large.save(HERE / "silene.icns", append_images=[render("silene.svg", s) for s in (32, 64, 128, 256, 512)])
images[256].save(HERE / "silene-256.png")
for size in (44, 50, 150):
    render("silene.svg", size).save(HERE / f"msix-{size}.png")
# Raw RGBA, so that the program needs no image decoder.
(HERE / "tray-32.rgba").write_bytes(images[32].tobytes())
(HERE / "tray-mono-36.rgba").write_bytes(render("silene-mono.svg", 36).tobytes())
