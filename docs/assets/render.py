# Renders the logo's raster files from its SVGs. Run from anywhere:
#   uv run --no-project --with cairosvg --with pillow python docs/assets/render.py
#
# social-preview.png: 1280 x 640, GitHub's size for a repository social preview. Dark by design,
#   with a green bar along the top and logo-dark.svg in the middle.
# favicon.ico: logo-mark.svg (the chip) at 32 px and logo-icon.svg at 16 px.
import io
import pathlib

import cairosvg
from PIL import Image

HERE = pathlib.Path(__file__).resolve().parent
BACKGROUND = "#151618"
GREEN = "#19c37d"
LOGO_HEIGHT = 300


def render(name, height):
    data = cairosvg.svg2png(url=str(HERE / name), output_height=height)
    return Image.open(io.BytesIO(data)).convert("RGBA")


preview = Image.new("RGBA", (1280, 640), BACKGROUND)
preview.paste(GREEN, (0, 0, 1280, 8))
logo = render("logo-dark.svg", LOGO_HEIGHT)
preview.alpha_composite(logo, ((1280 - logo.width) // 2, 8 + (632 - logo.height) // 2))
preview.convert("RGB").save(HERE / "social-preview.png")

chip = render("logo-mark.svg", 32)
icon = render("logo-icon.svg", 16)
chip.save(HERE / "favicon.ico", format="ICO", sizes=[(32, 32), (16, 16)], append_images=[icon])
print(f"wrote {HERE / 'social-preview.png'} and {HERE / 'favicon.ico'}")
