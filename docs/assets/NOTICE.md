# Logo assets

The IoF logo is drawn for this project and is covered by the project's licence, except for the
letters of the wordmark, which are derived from a font under its own licence (below). The mark is a
chip whose marking is a power symbol, with a flag flying from the power bar: a flag that turns
behaviour on and off, on a device. Every shape of the mark is an arc, a circle, a rounded rectangle,
a triangle or a straight line, drawn for this project.

## The wordmark's font

The word "IoF" in `logo.svg`, `logo-dark.svg`, `logo-light.svg`, `logo-mono-black.svg`,
`logo-mono-white.svg` (and in `social-preview.png`) is set in **Manrope Bold** (weight 700). These
files contain **outlines derived from the font**: the text was converted to SVG paths, so nothing
renders with a font and no font file is part of this repository.

- Font: Manrope, the variable font `Manrope[wght].ttf`, "Version 4.505", at weight 700.
- Designer: Mikhail Sharanda.
- Copyright, as in the font's own `OFL.txt`: `Copyright 2018 The Manrope Project Authors
  (https://github.com/googlefonts/manrope)`.
- Licence: SIL Open Font License, Version 1.1 (26 February 2007), text and FAQ at
  <https://openfontlicense.org>. The Font Software is not redistributed here; the licence allows its
  use to make artwork, and the outlines are shown with this notice.
- Source: the Google Fonts repository, `github.com/google/fonts`, directory `ofl/manrope`.
- Made with fontTools 4.69.1 (`varLib.instancer`, to fix the weight at 700) and opentype.js 1.3.4:
  the glyphs of "IoF" at a fixed size, as one path for "Io" and one for "F". The font has no kerning
  between these letters.

## Colours and files

The mark has **one set of colours on every background**: a slate package `#24354f`, silver pins
`#aab3bd`, a pin-1 dot `#3d5170`, a cream ring `#f6f4ef` and a green flag `#19c37d`. The letter "F"
is the same green everywhere. The only colour that changes is that of the letters "Io": `#d6d9de`
on dark and `#1c1d20` on light.

Contrast (WCAG 2 relative luminance): the green is 2.30:1 on white `#ffffff`, 2.16:1 on GitHub's light
canvas `#f6f8fa`, 7.88:1 on `#151618` and 8.24:1 on GitHub's dark `#0d1117`. The slate package is
12.37:1 on white but 1.53:1 on GitHub's dark, where the silver pins and the cream ring outline the
chip. Both are known trade-offs, to keep one set of colours everywhere; the letters "Io" carry the
name on either background.

| File | For | Mark | "Io" |
| --- | --- | --- | --- |
| `logo-mark.svg` | any background, 32 px and up | the chip | none |
| `logo-icon.svg` | any background, below 32 px, where the pins blur | the same glyph without the pins | none |
| `logo-dark.svg` | dark backgrounds | the chip | `#d6d9de` |
| `logo-light.svg` | light backgrounds | the chip | `#1c1d20` |
| `logo.svg` | follows `prefers-color-scheme` (dark when there is none) | the chip | `#d6d9de`; `#1c1d20` in light |
| `logo-mono-black.svg`, `logo-mono-white.svg` | one colour | black, white; the glyph is a hole in the package | the same |
| `social-preview.png` | dark by design | `logo-dark.svg` on `#151618` | `#d6d9de` |
| `favicon.ico` | any tab | the chip at 32 px, the icon at 16 px | none |

`logo-dark.svg` and `logo-light.svg` differ only in the colour of "Io". The README shows them through
a `<picture>`.

`social-preview.png` is 1280 x 640, GitHub's size for a repository social preview. It is set by hand
in the repository's settings (Settings, General, Social preview); the file does nothing until then.
It and `favicon.ico` are rendered from the SVGs by `render.py`; the command is at the top of that
file.
