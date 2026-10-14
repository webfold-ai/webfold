# Bundled fonts

The twelve `webfold-{sans,serif,mono}-{regular,bold,italic,bolditalic}.ttf` files are
**subsets of Liberation Fonts 2.1.5** (https://github.com/liberationfonts/liberation-fonts),
licensed under the SIL Open Font License 1.1 (`OFL.txt`). They are compiled into the webfold
binary (cargo feature `bundled-fonts`, on by default) and are the only fonts the renderer ever
uses: it never reads a host font.

How they were derived (a *Modified Version* in OFL terms):

```text
pyftsubset LiberationSans-Regular.ttf --no-hinting --layout-features=kern \
  --drop-tables+=GSUB,FFTM,gasp,name,post,fpgm,prep,cvt,DSIG,OS/2 --notdef-outline \
  --unicodes=U+0020-007E,U+00A0-00FF,U+0131,U+0152-0153,U+0160-0161,U+0178,U+017D-017E,U+0192,\
U+02C6,U+02DC,U+2013-2014,U+2018-201A,U+201C-201E,U+2020-2022,U+2026,U+2030,U+2039-203A,U+20AC,\
U+2122,U+2190-2193,U+2212,U+25A0,U+25CB,U+25CF,U+2713
```

(fonttools 4.66.1; same command for Serif and Mono and for each style.) Glyph outlines,
advances and `cmap` are unchanged. GPOS and GDEF are kept, narrowed to the `kern` feature, so
the renderer kerns pairs such as `AV` and `To` as the original faces do (Liberation Mono has no
`kern` feature, so its GPOS is empty). Hinting, GSUB, the legacy `kern` table (the subsetter
drops it; GPOS carries the same pairs), and the `name` table are removed, so the files carry no
font name at all and are distributed under the neutral `webfold-*` file names: the Reserved Font
Names (Liberation, Arimo, Tinos, Cousine) are not used by this Modified Version.
