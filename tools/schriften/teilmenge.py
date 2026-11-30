#!/usr/bin/env python3
"""Erzeugt die mitgelieferten OwnWrite-Schriften (crates/owndraw-core/fonts/OwnDraw*.ttf) neu.

Vorlagen (SIL OFL 1.1, siehe crates/owndraw-core/fonts/OFL.txt): Liberation Serif/Sans/Mono, Carlito, Caladea.
Die Teilmenge behält dieselben Zeichen wie die vorhandene Datei, die Unterschneidung (GPOS „kern“) und die
OpenType-Merkmale, die OwnWrite auswertet (GSUB), samt der dafür nötigen Ersatz-Glyphen. Zusätzlich bildet eine
cmap-Untertabelle (3,10) den Privatbereich U+F0000 + Glyphennummer auf jede Glyphe ab: so kann der Satz Ersatz-Glyphen
als Zeichen weiterreichen (siehe crates/owndraw-core/src/ownwrite/otl.rs). Die Namen-Tabelle der vorhandenen Datei
bleibt erhalten.

Aufruf (fontTools nötig): teilmenge.py <Ordner der vorhandenen Schriften> <Zielordner> <Familie> <Schnitt>
  Familie: Serif | Sans | Mono | Office | Antiqua, Schnitt: Regular | Italic | Bold | BoldItalic
"""
import os
import sys

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._c_m_a_p import CmapSubtable

SRC = {
    'Serif': '/usr/share/fonts/truetype/liberation/LiberationSerif-',
    'Sans': '/usr/share/fonts/truetype/liberation/LiberationSans-',
    'Mono': '/usr/share/fonts/truetype/liberation/LiberationMono-',
    'Office': '/usr/share/fonts/truetype/crosextra/Carlito-',
    'Antiqua': '/usr/share/fonts/truetype/crosextra/Caladea-',
}
FEATS = ['kern', 'liga', 'clig', 'dlig', 'smcp', 'c2sc', 'onum', 'lnum', 'tnum', 'pnum', 'frac', 'numr', 'dnom', 'sups',
         'subs', 'sinf', 'salt', 'zero', 'case'] + ['ss%02d' % i for i in range(1, 21)]

cur_dir, out_dir, fam, style = sys.argv[1:5]
name = 'OwnDraw%s-%s.ttf' % (fam, style)
cur = TTFont(os.path.join(cur_dir, name))
uni = sorted(u for u in cur.getBestCmap().keys() if u < 0xF0000)
src = TTFont(SRC[fam] + style + '.ttf')
opt = subset.Options()
opt.layout_features = FEATS
opt.hinting = False
opt.name_IDs = ['*']
opt.name_languages = ['*']
opt.notdef_outline = True
opt.glyph_names = False
opt.layout_closure = True
opt.drop_tables += ['DSIG', 'FFTM']
s = subset.Subsetter(opt)
s.populate(unicodes=uni)
s.subset(src)
src['name'] = cur['name']
full = dict(src.getBestCmap())
for gid, gn in enumerate(src.getGlyphOrder()):
    if gid > 0:
        full[0xF0000 + gid] = gn
t12 = CmapSubtable.newSubtable(12)
t12.platformID, t12.platEncID, t12.language, t12.cmap = 3, 10, 0, full
src['cmap'].tables = [t for t in src['cmap'].tables if t.format == 4] + [t12]
src.save(os.path.join(out_dir, name))
a, b = cur['hmtx'], src['hmtx']
ca, cb = cur.getBestCmap(), src.getBestCmap()
bad = [hex(u) for u in uni if a[ca[u]][0] != b[cb[u]][0]]
print(name, len(src.getGlyphOrder()), 'Glyphen, abweichende Vorschübe:', len(bad))
