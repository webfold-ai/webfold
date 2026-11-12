#!/usr/bin/env python3
"""Generates tests/vectors.txt: expected BigInt results from Python's big ints.

Standard library only. Deterministic: fixed seed, fixed operand sets.
Run as: python3 tests/oracle.py [output_path]

Line format:  OP ARG ... => RESULT
  integers    signed lowercase hex, e.g. -1f, 0
  strings     s:<hex of ASCII bytes>
  f64 bits    16 lowercase hex digits
  results     hex integer | ERR <Kind> | NONE | true | false | -1 | 0 | 1 | decimal | string
"""
import math
import os
import random
import re
import struct
import sys
from fractions import Fraction

SEED = 20260711
MAX_BITS = 1 << 20
SIZES = [0, 1, 2, 31, 32, 33, 63, 64, 65, 100, 1000]
DIGITS = "0123456789abcdefghijklmnopqrstuvwxyz"
WS = " \t\n\r\x0b\x0c"

rng = random.Random(SEED)
counts = {}
lines = []


def emit(op, args, result):
    counts[op] = counts.get(op, 0) + 1
    lines.append(f"{op} {' '.join(args)} => {result}")


def h(v):
    return ("-" if v < 0 else "") + format(abs(v), "x")


def bl(v):
    return abs(v).bit_length()


def to_radix(v, radix):
    if v == 0:
        return "0"
    out = []
    a = abs(v)
    while a:
        a, r = divmod(a, radix)
        out.append(DIGITS[r])
    return ("-" if v < 0 else "") + "".join(reversed(out))


def strhex(s):
    return "s:" + s.encode("ascii").hex()


def rand_val():
    nb = rng.choice(SIZES)
    if nb == 0:
        return 0
    v = rng.getrandbits(nb) | (1 << (nb - 1))
    return -v if rng.random() < 0.5 else v


def edges():
    s = {0, 1, -1}
    for k in range(131):
        for base in ((1 << k), (1 << k) - 1, (1 << k) + 1):
            s.add(base)
            s.add(-base)
    for v in (2**53 - 1, 2**53, 2**53 + 1, 2**63 - 1, 2**63, 2**63 + 1,
              2**64 - 1, 2**64, 2**64 + 1):
        s.add(v)
        s.add(-v)
    return sorted(s)


EDGES = edges()


def operand():
    return rng.choice(EDGES) if rng.random() < 0.3 else rand_val()


def pairs(n):
    return [(operand(), operand()) for _ in range(n)]


# ---------------------------------------------------------------- arithmetic
def expect_size(r):
    return "ERR TooLarge" if bl(r) > MAX_BITS else h(r)


def gen_binary(op, n):
    for a, b in pairs(n):
        if op == "add":
            res = expect_size(a + b)
        elif op == "sub":
            res = expect_size(a - b)
        elif op == "mul":
            if bl(a) + bl(b) > MAX_BITS + 1:
                res = "ERR TooLarge"
            else:
                res = expect_size(a * b)
        elif op in ("div", "rem"):
            if b == 0:
                res = "ERR DivisionByZero"
            else:
                q = abs(a) // abs(b)
                if (a < 0) != (b < 0):
                    q = -q
                if op == "div":
                    res = h(q)
                else:
                    res = h(a - q * b)  # truncating remainder: sign of dividend
        elif op == "and":
            res = expect_size(a & b)
        elif op == "or":
            res = expect_size(a | b)
        elif op == "xor":
            res = expect_size(a ^ b)
        else:
            raise ValueError(op)
        emit(op, [h(a), h(b)], res)


def shl_expected(a, n):
    if n >= 0:
        if a == 0:
            return "0"
        if n > MAX_BITS or bl(a) + n > MAX_BITS:
            return "ERR TooLarge"
        return h(a << n)
    k = min(-n, bl(a) + 1)  # shifting past the width gives 0 or -1
    return h(a >> k)


COUNTS_SHIFT = [0, 1, 2, 3, 7, 31, 32, 33, 53, 63, 64, 65, 100, 127, 128, 129, 200]


def gen_shifts(n):
    for _ in range(n):
        a = operand()
        k = rng.choice(COUNTS_SHIFT) * rng.choice([1, -1])
        if rng.random() < 0.05:
            k = rng.choice([2**53, -(2**53), 2**64, -(2**64), 2**20, -(2**20)])
        emit("shl", [h(a), h(k)], shl_expected(a, k))
        emit("shr", [h(a), h(k)], shl_expected(a, -k))


def pow_expected(a, e):
    if e < 0:
        return "ERR NegativeExponent"
    if e == 0:
        return "1"
    if a == 0:
        return "0"
    if abs(a) == 1:
        return "-1" if a < 0 and e % 2 == 1 else "1"
    if e > MAX_BITS:
        return "ERR TooLarge"
    if (bl(a) - 1) * e >= MAX_BITS:
        return "ERR TooLarge"
    return expect_size(a ** e)


def gen_pow(n):
    exps = [0, 1, 2, 3, 5, 7, 10, 64, 100, 128, 200, 1000]
    bases = [0, 1, -1, 2, -2, 3, -3, 5, 10, -10, 255, -255]
    for _ in range(n):
        a = rng.choice(bases) if rng.random() < 0.5 else operand()
        e = rng.choice(exps) if rng.random() < 0.8 else rng.choice(
            [-1, -5, 2**20, 2**20 + 1, 2**53, 2**64, -(2**53)])
        if abs(a) > 2**1100 or (abs(a) >= 2 and e > 300 and bl(a) > 4):
            continue  # keep the oracle's own pow cheap; the size rule is covered below
        emit("pow", [h(a), h(e)], pow_expected(a, e))


def gen_pow_big_base_rule():
    # Size rule at the boundary: (bl-1)*e vs MAX_BITS, exact.
    for e in (2**20 - 1, 2**20, 2**20 + 1):
        emit("pow", ["2", h(e)], pow_expected(2, e))
    for k in (1, 2, 3, 1 << 18, 1 << 20):
        emit("pow", [h((1 << 2) - 1), h(k)], pow_expected(3, k))


def gen_unary(n):
    for v in EDGES:
        emit("neg", [h(v)], h(-v))
        emit("not", [h(v)], expect_size(~v))
        emit("bitlen", [h(v)], str(bl(v)))
        emit("signum", [h(v)], str((v > 0) - (v < 0)))
        emit("wrap64", [h(v)], str(((v + 2**63) % 2**64) - 2**63))
        emit("wrapu64", [h(v)], str(v % 2**64))
        emit("as_i64", [h(v)], str(v) if -2**63 <= v < 2**63 else "NONE")
        emit("as_u64", [h(v)], str(v) if 0 <= v < 2**64 else "NONE")
    for _ in range(n):
        v = operand()
        emit("neg", [h(v)], h(-v))
        emit("not", [h(v)], expect_size(~v))


def asint_expected(bits, x):
    if bits == 0:
        return "0"
    if bits > bl(x):
        return h(x)  # |x| < 2^bl <= 2^(bits-1): already in range
    m = x % (1 << bits)
    if m >= 1 << (bits - 1):
        m -= 1 << bits
    return h(m)


def asuint_expected(bits, x):
    if bits == 0:
        return "0"
    if x >= 0 and bits > bl(x):
        return h(x)
    if bits > MAX_BITS:
        return "ERR TooLarge"
    return h(x % (1 << bits))


def gen_as_n(n):
    bitsl = [0, 1, 2, 3, 7, 8, 31, 32, 33, 63, 64, 65, 100, 127, 128, 129, 255, 256]
    for _ in range(n):
        x = operand()
        bits = rng.choice(bitsl) if rng.random() < 0.8 else rng.choice(
            [2**53 - 1, 2**53, 2**40, 2**30 + 7, 2**20, 2**20 + 1])
        if bits > 2000:
            # Huge widths: the oracle only uses the mathematical shortcut.
            pass
        emit("asintn", [h(bits), h(x)], asint_expected(bits, x))
        emit("asuintn", [h(bits), h(x)], asuint_expected(bits, x))


def gen_cmp(n):
    for a, b in pairs(n):
        emit("cmp", [h(a), h(b)], str((a > b) - (a < b)))


# ------------------------------------------------------------- formatting
def gen_tostr(n):
    for _ in range(n):
        for radix in (8, 10, 16, 36):
            v = operand()
            emit("tostr", [str(radix), h(v)], to_radix(v, radix))
    for _ in range(n // 2):
        v = operand()
        if bl(v) <= 130:
            emit("tostr", ["2", h(v)], to_radix(v, 2))
    for radix in (2, 8, 10, 16, 36):
        emit("tostr", [str(radix), "0"], "0")


PARSE_RE = {}


def parse_expected(radix, s):
    if not (2 <= radix <= 36):
        return "ERR InvalidRadix"
    chars = DIGITS[:radix] + DIGITS[:radix].upper()
    body_pat = "[" + chars + "]+"
    pat = ("[+-]?" + body_pat) if radix == 10 else body_pat
    if re.fullmatch(pat, s) is None:
        return "ERR Syntax"
    v = int(s, radix) if not s.startswith(("+", "-")) else int(s[1:], radix) * (
        -1 if s[0] == "-" else 1)
    return "ERR TooLarge" if bl(v) > MAX_BITS else h(v)


def gen_parse(n):
    radixes = [2, 3, 8, 10, 16, 36]
    for _ in range(n):
        radix = rng.choice(radixes)
        digs = DIGITS[:radix] + DIGITS[:radix].upper()
        length = rng.randint(0, 60)
        s = "".join(rng.choice(digs) for _ in range(length))
        if radix == 10 and rng.random() < 0.3:
            s = rng.choice(["+", "-"]) + s
        if rng.random() < 0.15:
            s = s + rng.choice(" x_.-+eZ!")  # invalid tail
        emit("parse", [str(radix), strhex(s)], parse_expected(radix, s))
    for _ in range(n // 3):
        radix = rng.choice([2, 10, 16])
        s = "".join(rng.choice("0123456789abcdefxo +-_.e\t") for _ in range(rng.randint(0, 12)))
        emit("parse", [str(radix), strhex(s)], parse_expected(radix, s))
    for radix in (0, 1, 37, 100):
        emit("parse", [str(radix), strhex("1")], "ERR InvalidRadix")
    # Too large: 2^20 + 1 bits as hex.
    big = "f" * ((MAX_BITS // 4) + 2)
    emit("parse", ["16", strhex(big)], parse_expected(16, big))


JS_RE = {16: "[0-9a-fA-F]+", 8: "[0-7]+", 2: "[01]+"}


def js_expected(s):
    t = s.strip(WS)
    if t == "":
        return "0"
    if len(t) > 2 and t[0] == "0" and t[1] in "xXoObB":
        radix = {"x": 16, "o": 8, "b": 2}[t[1].lower()]
        body = t[2:]
        if re.fullmatch(JS_RE[radix], body) is None:
            return "ERR Syntax"
        return h(int(body, radix))
    if re.fullmatch(r"[+-]?[0-9]+", t) is None:
        return "ERR Syntax"
    return h(int(t, 10))


def gen_parse_js(n):
    fixed = ["", "  12  ", "0x10", "0X1f", "0o17", "0b101", "-5", "+5", "1.5", "1e3",
             "0x", "-0x1", "+0x1", "1_000", "0b2", "\t\n 0x7f \x0b", " \x00 1",
             "00012", "-0", "0o", "0b", "99999999999999999999999999"]
    for s in fixed:
        emit("parsejs", [strhex(s)], js_expected(s))
    alphabet = "0123456789abcdefxXoObB +-_.en\t"
    for _ in range(n):
        if rng.random() < 0.5:
            v = rand_val()
            prefix = rng.choice(["", "", "0x", "0o", "0b", "-", "+", " "])
            radix = {"0x": 16, "0o": 8, "0b": 2}.get(prefix, 10)
            body = to_radix(abs(v), radix)
            s = prefix + body + rng.choice(["", "", " ", "n", "."])
            if v < 0 and prefix in ("", "-") and rng.random() < 0.5:
                s = "-" + body
        else:
            s = "".join(rng.choice(alphabet) for _ in range(rng.randint(0, 10)))
        emit("parsejs", [strhex(s)], js_expected(s))


# ------------------------------------------------------------------ floats
def f_bits(f):
    return struct.pack(">d", f).hex()


def gen_from_f64(n):
    specials = [0.0, -0.0, 1.0, -1.0, 1.5, 0.5, 2.0**53, 2.0**53 + 2.0, 2.0**63, 2.0**64,
                1e308, -1e308, 5e-324, -5e-324, 2.0**-1074, math.inf, -math.inf, math.nan,
                2.0**1023, 4.9e-324, 1e21, 123456789.0]
    for f in specials:
        emit("fromf64", [f_bits(f)], fromf64_expected(f))
    for _ in range(n):
        choice = rng.random()
        if choice < 0.45:
            raw = rng.getrandbits(64).to_bytes(8, "big")
            f = struct.unpack(">d", raw)[0]
        elif choice < 0.75:
            f = to_f64_py(rand_val())  # integral, may overflow to inf
        elif choice < 0.85:
            f = struct.unpack(">d", bytes([0, 0, 0, 0, 0, 0, rng.randint(0, 15), rng.getrandbits(8)]))[0]
        else:
            f = float(rng.randint(-10**6, 10**6)) / rng.choice([1, 2, 4, 1024])
        emit("fromf64", [f_bits(f)], fromf64_expected(f))


def fromf64_expected(f):
    if not math.isfinite(f):
        return "NONE"
    if f != int(f):
        return "NONE"
    return h(int(f))


def to_f64_py(v):
    try:
        return float(v)
    except OverflowError:
        return math.inf if v > 0 else -math.inf


def gen_to_f64():
    for v in EDGES:
        emit("tof64", [h(v)], f_bits(to_f64_py(v)))
    for _ in range(700):
        v = operand()
        emit("tof64", [h(v)], f_bits(to_f64_py(v)))
    # Ties around 2^53 + 1 and 2^64 + 2^11 (round-half-even boundaries).
    for v in (2**53 + 1, 2**53 + 3, 2**54 + 2, 2**64 + 2**11, 2**64 + 2**11 + 1,
              2**65 + 2**12, 2**1024 - 2**970, 2**1024 - 2**970 - 1, 2**1024 - 1):
        emit("tof64", [h(v)], f_bits(to_f64_py(v)))
        emit("tof64", [h(-v)], f_bits(to_f64_py(-v)))


def cmp_f64_expected(x, f):
    if math.isnan(f):
        return "NONE"
    if f == math.inf:
        return "-1"
    if f == -math.inf:
        return "1"
    fx, ff = Fraction(x), Fraction(f)
    return str((fx > ff) - (fx < ff))


def gen_cmp_f64(n):
    cands = [0.0, -0.0, 1.5, -1.5, 0.5, -0.5, 2.0**53, math.inf, -math.inf, math.nan,
             2.0**64, -(2.0**63), 5e-324, 1e300]
    for _ in range(n):
        x = operand()
        r = rng.random()
        if r < 0.3:
            f = to_f64_py(x)
        elif r < 0.5:
            f = math.nextafter(to_f64_py(x), rng.choice([math.inf, -math.inf]))
        elif r < 0.7 and abs(x) < 2**52:
            f = float(x) + rng.choice([0.5, -0.5, 0.25])
        else:
            f = rng.choice(cands)
        emit("cmpf64", [h(x), f_bits(f)], cmp_f64_expected(x, f))
        emit("eqf64", [h(x), f_bits(f)],
             "false" if cmp_f64_expected(x, f) in ("NONE", "-1", "1") else "true")


def gen_parse_long():
    # Leading zeros must not count toward the size limit; invalid digits win over size.
    cases = [
        ("16", "0" * 300000 + "1", "1"),
        ("10", "0" * 400000 + "5", "5"),
        ("10", "-" + "0" * 300000 + "7", "-7"),
        ("2", "0" * 300000 + "1", "1"),
        ("16", "f" * 300000 + "g", "ERR Syntax"),
        ("2", "0" * 300000 + "2", "ERR Syntax"),
        ("10", "0" * 100000 + "9" * 350000, "ERR TooLarge"),
        ("16", "f" * (MAX_BITS // 4 + 2) + "!", "ERR Syntax"),
    ]
    for radix, s, expected in cases:
        emit("parse", [radix, strhex(s)], expected)
    emit("parsejs", [strhex("0x" + "0" * 300000 + "ff")], "ff")
    emit("parsejs", [strhex("0x" + "f" * 300000 + "g")], "ERR Syntax")


# Limb values chosen to make Knuth D's qhat estimate overshoot (add-back branch).
DIV_LIMBS = [0, 1, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFE, 0xFFFFFFFF]


def from_limbs(ls):
    return sum(limb << (32 * i) for i, limb in enumerate(ls))


def gen_div_targeted(n):
    for _ in range(n):
        a_limbs = [rng.choice(DIV_LIMBS) for _ in range(rng.randint(3, 8))]
        b_limbs = [rng.choice(DIV_LIMBS) for _ in range(rng.randint(2, 4))]
        if b_limbs[-1] == 0:
            b_limbs[-1] = rng.choice(DIV_LIMBS[2:])
        a = from_limbs(a_limbs)
        b = from_limbs(b_limbs)
        if rng.random() < 0.5:
            a = -a
        if rng.random() < 0.5:
            b = -b
        q = abs(a) // abs(b)
        if (a < 0) != (b < 0):
            q = -q
        emit("div", [h(a), h(b)], h(q))
        emit("rem", [h(a), h(b)], h(a - q * b))


# ---------------------------------------------------------------- main
def main():
    gen_binary("add", 1800)
    gen_binary("sub", 1800)
    gen_binary("mul", 1800)
    gen_binary("div", 1800)
    gen_binary("rem", 1800)
    gen_binary("and", 1500)
    gen_binary("or", 1500)
    gen_binary("xor", 1500)
    gen_shifts(900)
    gen_pow(900)
    gen_pow_big_base_rule()
    gen_unary(300)
    gen_as_n(700)
    gen_cmp(1000)
    gen_tostr(600)
    gen_parse(700)
    gen_parse_long()
    gen_div_targeted(4000)
    gen_parse_js(700)
    gen_from_f64(900)
    gen_to_f64()
    gen_cmp_f64(1000)

    out_path = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
        os.path.dirname(os.path.abspath(__file__)), "vectors.txt")
    with open(out_path, "w", encoding="ascii", newline="\n") as fh:
        fh.write(f"# generated by tests/oracle.py seed={SEED} max_bits={MAX_BITS}\n")
        for line in lines:
            fh.write(line + "\n")
    total = sum(counts.values())
    for op in sorted(counts):
        print(f"{op:10s} {counts[op]}", file=sys.stderr)
    print(f"total      {total}", file=sys.stderr)


if __name__ == "__main__":
    main()
