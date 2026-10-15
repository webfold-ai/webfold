# Bundled fonts

The twelve `webfold-{sans,serif,mono}-{regular,bold,italic,bolditalic}.ttf` files are
**subsets of Liberation Fonts 2.1.5** (https://github.com/liberationfonts/liberation-fonts),
licensed under the SIL Open Font License 1.1 (`OFL.txt`). They are compiled into the webfold
binary (cargo feature `bundled-fonts`, on by default) and are the only fonts the renderer ever
uses: it never reads a host font.

How they were derived (a *Modified Version* in OFL terms):

```text
pyftsubset LiberationSans-Regular.ttf --no-hinting \
  --layout-features=kern,ccmp,locl,rlig,liga,clig,mark,mkmk \
  --drop-tables+=FFTM,gasp,name,post,fpgm,prep,cvt,DSIG,OS/2 --notdef-outline \
  --unicodes=U+0020-007E,U+00A0-00FF,U+0131,U+0152-0153,U+0160-0161,U+0178,U+017D-017E,U+0192,\
U+02C6,U+02DC,U+2013-2014,U+2018-201A,U+201C-201E,U+2020-2022,U+2026,U+2030,U+2039-203A,U+20AC,\
U+2122,U+2190-2193,U+2212,U+25A0,U+25CB,U+25CF,U+2713,U+02E5-02E9,U+0300-036F
```

(fonttools 4.66.1; same command for Serif and Mono and for each style, with the Liberation
file of that family and style.) Every codepoint of the previous subset keeps its glyph
outline and advance (compared by expanded coordinates in all twelve faces); the `cmap` gains the
tone letters U+02E5-U+02E9 and the combining diacritical marks U+0300-U+036F.

The layout tables are kept and narrowed to the features the shaper admits (`src/render/shape.rs`):
GSUB `ccmp`, `locl`, `rlig`, `liga`, `clig` (Sans and Serif carry the `ccmp` ligatures of the
IPA tone letters U+02E5-U+02E9); GPOS `kern` (pair kerning such as `AV` and `To`) and
`mark` (mark-to-base attachment, for example `e` + U+0301 in Sans); GDEF for the glyph classes.
Sans also keeps its `mkmk` MarkToMark lookups, which the shaper does not apply: Liberation Sans's
GDEF classes its combining marks as bases (class 1), so a MarkToMark lookup, which attaches only
to a preceding GDEF mark, never fires in it (HarfBuzz gives Sans Regular the same positions with
`mkmk` on or off, for example `q` U+0301 U+0307).
Liberation 2.1.5 has no `liga` or `clig` feature, and Liberation Mono has no Latin `ccmp`
ligatures, so only the faces named above form any ligature. Hinting, the `name` and `post`
tables, the legacy `kern` table (GPOS carries the same pairs), `OS/2` and `DSIG` are removed, so
the files carry no font name at all and are distributed under the neutral `webfold-*` file names:
the Reserved Font Names (Liberation, Arimo, Tinos, Cousine) are not used by this Modified Version.
