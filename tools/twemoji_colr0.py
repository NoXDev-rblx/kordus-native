"""Convert the Twemoji COLRv1 (+SVG) font into a COLRv0 font.

The text renderer used by Kordus Native (cosmic-text + swash) draws COLRv0
colour glyphs only. Twemoji's COLRv1 paint graphs use flat colours, so they
flatten losslessly into v0 layers: every PaintGlyph/PaintSolid becomes one
layer; transforms are baked into new outline glyphs; alpha is baked into
extra CPAL entries. The SVG table is dropped.

Usage: python3 -I twemoji_colr0.py <in.ttf> <out.ttf>
Twemoji graphics: (c) Twitter, Inc and other contributors, CC-BY 4.0.
"""
import sys
from fontTools.ttLib import TTFont
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.pens.transformPen import TransformPen
from fontTools.misc.transform import Transform, Identity
from fontTools.colorLib.builder import buildCOLR, buildCPAL

src, dst = sys.argv[1], sys.argv[2]
f = TTFont(src)
colr = f["COLR"].table
layers_list = colr.LayerList.Paint
glyf = f["glyf"]
gs = f.getGlyphSet()
order = list(f.getGlyphOrder())
hmtx = f["hmtx"]

cpal = f["CPAL"]
base_palette = [(c.red / 255, c.green / 255, c.blue / 255, c.alpha / 255) for c in cpal.palettes[0]]
palette = list(base_palette)
alpha_index = {}


def color_index(idx, alpha):
    if alpha >= 0.999:
        return idx
    key = (idx, round(alpha, 3))
    if key not in alpha_index:
        r, g, b, a = base_palette[idx]
        palette.append((r, g, b, a * alpha))
        alpha_index[key] = len(palette) - 1
    return alpha_index[key]


transformed = {}


def glyph_with(name, t):
    if t == Identity:
        return name
    key = (name, tuple(round(v, 4) for v in t))
    if key in transformed:
        return transformed[key]
    pen = TTGlyphPen(None)
    gs[name].draw(TransformPen(pen, t))
    new = f"{name}.t{len(transformed)}"
    g = pen.glyph()
    glyf[new] = g
    # The left side bearing must equal xMin, or renderers shift the outline.
    g.recalcBounds(glyf)
    hmtx[new] = (hmtx[name][0], getattr(g, "xMin", 0))
    order.append(new)
    transformed[key] = new
    return new


def walk(p, t, out):
    fmt = p.Format
    if fmt == 1:  # PaintColrLayers
        for i in range(p.FirstLayerIndex, p.FirstLayerIndex + p.NumLayers):
            walk(layers_list[i], t, out)
    elif fmt == 10:  # PaintGlyph
        s = p.Paint
        assert s.Format == 2, s.Format  # PaintSolid
        out.append((glyph_with(p.Glyph, t), color_index(s.PaletteIndex, s.Alpha)))
    elif fmt == 12:  # PaintTransform
        m = p.Transform
        walk(p.Paint, t.transform((m.xx, m.yx, m.xy, m.yy, m.dx, m.dy)), out)
    elif fmt == 14:  # PaintTranslate
        walk(p.Paint, t.translate(p.dx, p.dy), out)
    elif fmt == 18:  # PaintScaleAroundCenter
        walk(p.Paint, t.translate(p.centerX, p.centerY).scale(p.scaleX, p.scaleY).translate(-p.centerX, -p.centerY), out)
    elif fmt == 22:  # PaintScaleUniformAroundCenter
        walk(p.Paint, t.translate(p.centerX, p.centerY).scale(p.scale).translate(-p.centerX, -p.centerY), out)
    else:
        raise SystemExit(f"unsupported paint format {fmt}")


bases = {}
for rec in colr.BaseGlyphList.BaseGlyphPaintRecord:
    out = []
    walk(rec.Paint, Identity, out)
    bases[rec.BaseGlyph] = out

f.setGlyphOrder(order)
f["maxp"].numGlyphs = len(order)
f["post"].formatType = 3.0  # drop glyph names, smaller file
f["COLR"] = buildCOLR(bases, version=0, glyphMap=f.getReverseGlyphMap())
f["CPAL"] = buildCPAL([palette])
del f["SVG "]
# Base glyphs only carry monochrome fallback outlines, which a COLR renderer
# never draws; emptying them shrinks the font from ~7.5 MB to ~1.6 MB.
from fontTools.ttLib.tables._g_l_y_f import Glyph
layer_glyphs = {g for layers in bases.values() for g, _ in layers}
for base in bases:
    if base not in layer_glyphs:
        glyf[base] = Glyph()
for rec in f["name"].names:
    if rec.nameID in (1, 3, 4, 16):
        rec.string = "Twemoji"
    elif rec.nameID == 6:
        rec.string = "Twemoji"
f.save(dst)
print(f"{len(bases)} colour glyphs, {len(transformed)} transformed layers, {len(palette)} colours")
