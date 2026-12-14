"""Rebuild the tiny geometric test faces with fontTools. No system fonts are read."""
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen


def build(name, ascent, descent, shapes):
    font = FontBuilder(1000, isTTF=True)
    font.font.recalcTimestamp = False
    font.font["head"].created = font.font["head"].modified = 2082844800
    font.setupGlyphOrder([glyph for glyph, *_ in shapes])
    font.setupCharacterMap({ord(char): glyph for glyph, char, *_ in shapes if char})
    outlines, metrics = {}, {}
    for glyph, _, width, height, advance in shapes:
        pen = TTGlyphPen(None)
        pen.moveTo((0, 0))
        pen.lineTo((0, height))
        pen.lineTo((width, height))
        pen.lineTo((width, 0))
        pen.closePath()
        outlines[glyph] = pen.glyph()
        metrics[glyph] = (advance, 0)
    font.setupGlyf(outlines)
    font.setupHorizontalMetrics(metrics)
    font.setupHorizontalHeader(ascent=ascent, descent=descent)
    font.setupOS2(sTypoAscender=ascent, sTypoDescender=descent,
                  usWinAscent=ascent, usWinDescent=-descent)
    font.setupNameTable({"familyName": name, "styleName": "Regular"})
    font.setupPost()
    font.setupMaxp()
    font.save(Path(__file__).with_name(name + ".ttf"))


if __name__ == "__main__":
    # Glyph 1 is deliberately different in each face. A is available in
    # both. Only the first face supplies the Unicode replacement character.
    build("Primary", 640, -160, [
        (".notdef", None, 100, 100, 200),
        ("A", "A", 200, 400, 300),
        ("replacement", "\ufffd", 80, 200, 400),
    ])
    build("Fallback", 1000, -240, [
        (".notdef", None, 100, 100, 200),
        ("Omega", "\u03a9", 320, 600, 600),
        ("A", "A", 400, 800, 900),
    ])
