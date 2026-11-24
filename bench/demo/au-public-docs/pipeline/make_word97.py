#!/usr/bin/env python3
"""Writes a minimal Word 97 .doc (OLE compound file, WordDocument + 0Table streams) with synthetic text."""
import struct, sys
SECTOR = 512
def ole(streams):
    dir_sectors = -(-(1 + len(streams)) // 4)
    nxt = 1 + dir_sectors
    fat = [0xFFFFFFFD] + [(2 + k) if k + 1 < dir_sectors else 0xFFFFFFFE for k in range(dir_sectors)]
    starts, padded = [], []
    for _, d in streams:
        d = bytearray(d)
        while len(d) < 4096 or len(d) % SECTOR: d.append(0)
        n = len(d) // SECTOR; starts.append(nxt)
        fat += [(nxt + k + 1) if k + 1 < n else 0xFFFFFFFE for k in range(n)]
        nxt += n; padded.append(bytes(d))
    hdr = bytearray(SECTOR); hdr[:8] = bytes([0xD0,0xCF,0x11,0xE0,0xA1,0xB1,0x1A,0xE1])
    struct.pack_into('<HHHHH', hdr, 0x18, 0x3E, 3, 0xFFFE, 9, 6)
    struct.pack_into('<I', hdr, 0x2C, 1); struct.pack_into('<I', hdr, 0x30, 1)
    struct.pack_into('<I', hdr, 0x38, 4096); struct.pack_into('<I', hdr, 0x3C, 0xFFFFFFFE); struct.pack_into('<I', hdr, 0x44, 0xFFFFFFFE)
    for k in range(109): struct.pack_into('<I', hdr, 0x4C + 4 * k, 0 if k == 0 else 0xFFFFFFFF)
    fs = bytearray(b'\xff' * SECTOR)
    for k, v in enumerate(fat): struct.pack_into('<I', fs, 4 * k, v)
    dr = bytearray(dir_sectors * SECTOR)
    def entry(k, name, kind, start, size):
        e = dr[k*128:(k+1)*128]
        u = name.encode('utf-16le'); e[:len(u)] = u
        struct.pack_into('<H', e, 0x40, len(u) + 2); e[0x42] = kind
        for o in (0x44, 0x48, 0x4C): struct.pack_into('<I', e, o, 0xFFFFFFFF)
        struct.pack_into('<I', e, 0x74, start); struct.pack_into('<Q', e, 0x78, size)
        dr[k*128:(k+1)*128] = e
    entry(0, 'Root Entry', 5, 0xFFFFFFFE, 0)
    for k, ((name, _), s, d) in enumerate(zip(streams, starts, padded)): entry(k + 1, name, 2, s, len(d))
    return bytes(hdr) + bytes(fs) + bytes(dr) + b''.join(padded)
def word97(pieces):
    word = bytearray(0x800); cps = [0]; pcds = []
    for text, compressed in pieces:
        b = text.encode('cp1252') if compressed else text.encode('utf-16le')
        at = len(word); word += b
        pcds.append(((at * 2) | 0x40000000) if compressed else at); cps.append(cps[-1] + len(text))
    struct.pack_into('<HH', word, 0, 0xA5EC, 0x00C1); struct.pack_into('<H', word, 32, 14); struct.pack_into('<H', word, 62, 22)
    struct.pack_into('<I', word, 64 + 12, cps[-1]); struct.pack_into('<H', word, 152, 93)
    plc = b''.join(struct.pack('<I', c) for c in cps) + b''.join(struct.pack('<HIH', 0, fc, 0) for fc in pcds)
    clx = bytes([1, 2, 0, 0xAA, 0xBB, 2]) + struct.pack('<I', len(plc)) + plc
    struct.pack_into('<II', word, 154 + 33 * 8, 0, len(clx))
    return ole([('WordDocument', bytes(word)), ('0Table', clx)])
text = ("Census and Statistics Ordinance (synthetic test document)\r"
        "Short title\rThis Ordinance may be cited as the Census Ordinance 1961.\r"
        "Item\x07Value\x07\x07Householders\x07210\x07\x07After the table.\r")
open(sys.argv[1], 'wb').write(word97([(text[:60], True), (text[60:], False)]))
