"""Encoding fixture (track 3). Federal-Court-style: a UTF-8 search-results page links to judgments in
Windows-1250, Windows-1252, mislabelled, conflicting, double-encoded and mixed encodings.
Every case has a KNOWN TRUTH (the intended Unicode strings). `CASES` is imported by the scorer; the server
never exposes truth. Localhost only, ephemeral port printed as {"port": N}."""
import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# --- intended text -----------------------------------------------------------------------------------------------
CZ = dict(
    names=["Dvořák", "Łukasz Żółkiewski", "Šimek", "Škoda Auto", "Příliš žluťoučký kůň"],
    punct=["„citát“", "§ 12 odst. 3", "–"],
)
AU = dict(
    names=["Séan Ó Súilleabháin", "Bjørn Åkesson", "Müller", "Nuñez"],
    punct=["“reasonable grounds”", "‘the Act’", "s 18(1)(a) – (c)", "§ 12", "—", "…"],
)


def page(title, body_html, meta=""):
    return f"<!DOCTYPE html><html><head>{meta}<title>{title}</title></head><body><h1>{title}</h1>{body_html}</body></html>"


def cz_html():
    return page("Škoda Auto v Dvořák",
                "<p>Příliš žluťoučký kůň: Łukasz Żółkiewski a Šimek podali žalobu proti Škoda Auto. "
                "Soud uvedl: „citát“ podle § 12 odst. 3 – rozsudek potvrzen.</p><p>Strana: Dvořák.</p>")


def au_html():
    return page("Séan Ó Súilleabháin v Bjørn Åkesson Pty Ltd",
                "<p>Müller and Nuñez argued that there were “reasonable grounds” under ‘the Act’ at s 18(1)(a) – (c) and § 12 — "
                "the Court disagreed…</p><p>Applicant: Séan Ó Súilleabháin; respondent: Bjørn Åkesson.</p>")


def w1252(bs):  # WHATWG windows-1252: the five undefined bytes map to the C1 controls U+0081 etc., as browsers do
    return "".join(bytes([b]).decode("cp1252") if b not in (0x81, 0x8D, 0x8F, 0x90, 0x9D) else chr(b) for b in bs)


def mojibake(s):  # UTF-8 bytes read as windows-1252 then re-encoded as UTF-8 (the classic double encoding)
    return w1252(s.encode("utf-8"))


def build_cases():
    cz, au = cz_html(), au_html()
    CZT = CZ["names"] + CZ["punct"]
    AUT = AU["names"] + AU["punct"]
    c = []

    def add(cid, klass, desc, body, ctype, truth):
        c.append(dict(id=cid, klass=klass, desc=desc, body=body, ctype=ctype, truth=truth))

    m1250 = '<meta charset="windows-1250">'
    m1252 = '<meta charset="windows-1252">'
    # declared correctly
    add("cp1250-header", "declared", "windows-1250 body, header windows-1250", cz.encode("cp1250"), "text/html; charset=windows-1250", CZT)
    add("cp1252-header", "declared", "windows-1252 body, header windows-1252", au.encode("cp1252"), "text/html; charset=windows-1252", AUT)
    add("cp1250-meta-only", "declared", "windows-1250 body, no header charset, meta charset", cz.replace("<head>", "<head>" + m1250).encode("cp1250"), "text/html", CZT)
    add("cp1252-meta-only", "declared", "windows-1252 body, no header charset, meta charset", au.replace("<head>", "<head>" + m1252).encode("cp1252"), "text/html", AUT)
    add("cp1252-meta-httpequiv", "declared", "windows-1252 body, http-equiv content-type meta only",
        au.replace("<head>", '<head><meta http-equiv="Content-Type" content="text/html; charset=windows-1252">').encode("cp1252"), "text/html", AUT)
    # mislabelled
    add("cp1252-as-latin1", "mislabelled", "windows-1252 body labelled ISO-8859-1 (browsers treat it as windows-1252)", au.encode("cp1252"), "text/html; charset=iso-8859-1", AUT)
    add("cp1252-as-utf8", "mislabelled", "windows-1252 body wrongly labelled utf-8", au.encode("cp1252"), "text/html; charset=utf-8", AUT)
    add("cp1250-as-utf8", "mislabelled", "windows-1250 body wrongly labelled utf-8", cz.encode("cp1250"), "text/html; charset=utf-8", CZT)
    add("cp1250-as-latin1", "mislabelled", "windows-1250 body labelled iso-8859-1 (indistinguishable from windows-1252 by label)", cz.encode("cp1250"), "text/html; charset=iso-8859-1", CZT)
    add("cp1252-no-label", "unlabelled", "windows-1252 body, no header, no meta", au.encode("cp1252"), "text/html", AUT)
    add("cp1250-no-label", "unlabelled", "windows-1250 body, no header, no meta", cz.encode("cp1250"), "text/html", CZT)
    add("utf8-no-label", "unlabelled", "UTF-8 body, no header, no meta", au.encode("utf-8"), "text/html", AUT)
    # header vs meta conflicts (HTML standard: the header wins)
    add("conflict-header-1252-meta-utf8", "conflict", "header windows-1252 (correct), meta says utf-8",
        au.replace("<head>", '<head><meta charset="utf-8">').encode("cp1252"), "text/html; charset=windows-1252", AUT)
    add("conflict-header-utf8-meta-1250", "conflict", "header utf-8, meta windows-1250, body windows-1250 (meta is the truth)",
        cz.replace("<head>", "<head>" + m1250).encode("cp1250"), "text/html; charset=utf-8", CZT)
    # double encoded
    add("double-utf8-header-utf8", "double", "UTF-8 read as windows-1252 and re-encoded; header utf-8", mojibake(au).encode("utf-8"), "text/html; charset=utf-8", AUT)
    add("double-utf8-cz", "double", "same, Czech/Polish text", mojibake(cz).encode("utf-8"), "text/html; charset=utf-8", CZT)
    # mixed within one page: UTF-8 search result list + a windows-1252 excerpt in the same byte stream
    mixed_head = ("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Results</title></head><body><h1>Search results</h1>"
                  "<ul><li>Dvořák v Müller [2020] FCA 7</li><li>Séan Ó Súilleabháin v Nuñez [2019] FCA 9</li></ul><h2>Excerpt</h2><pre>").encode("utf-8")
    excerpt = "The Court held “reasonable grounds” – see s 18(1)(a) – § 12 — Bjørn Åkesson’s appeal…".encode("cp1252")
    add("mixed-utf8-and-cp1252", "mixed", "UTF-8 results list plus a windows-1252 excerpt in the same document",
        mixed_head + excerpt + b"</pre></body></html>", "text/html; charset=utf-8",
        ["Dvořák", "Müller", "Séan Ó Súilleabháin", "Nuñez", "“reasonable grounds”", "s 18(1)(a) – § 12 —", "Bjørn Åkesson’s", "…"])
    # documents
    txt1252 = "Reasons for judgment\r\n\r\nSéan Ó Súilleabháin v Bjørn Åkesson Pty Ltd\r\n“reasonable grounds” – s 18(1)(a) – (c); § 12 — ‘the Act’…\r\n".encode("cp1252")
    add("txt-cp1252-header", "document", "text/plain windows-1252, header", txt1252, "text/plain; charset=windows-1252",
        ["Séan Ó Súilleabháin", "Bjørn Åkesson", "“reasonable grounds”", "‘the Act’", "§ 12", "—", "…"])
    add("txt-cp1252-no-label", "document", "text/plain windows-1252, no charset", txt1252, "text/plain",
        ["Séan Ó Súilleabháin", "Bjørn Åkesson", "“reasonable grounds”", "‘the Act’", "§ 12", "—", "…"])
    txt1250 = "Rozsudek\r\n\r\nŠkoda Auto proti Dvořák\r\nŁukasz Żółkiewski: „citát“ podle § 12 odst. 3 – potvrzeno.\r\n".encode("cp1250")
    add("txt-cp1250-header", "document", "text/plain windows-1250, header", txt1250, "text/plain; charset=windows-1250",
        ["Škoda Auto", "Dvořák", "Łukasz Żółkiewski", "„citát“", "§ 12 odst. 3", "–"])
    rtf = (r"{\rtf1\ansi\ansicpg1250\deff0{\fonttbl{\f0 Arial;}}\f0 Rozsudek: \'8akoda Auto proti Dvo\'f8\'e1k, "
           r"\'a3ukasz \'af\'f3\'b3kiewski, \'84cit\'e1t\'93 \'a7 12 odst. 3 \'96 potvrzeno.}").encode("ascii")
    add("rtf-cp1250", "document", "RTF with \\ansicpg1250 hex escapes", rtf, "application/rtf",
        ["Škoda Auto", "Dvořák", "Łukasz Żółkiewski", "„citát“", "§ 12 odst. 3", "–"])
    # held-out cases: strings and shapes that were NOT used while the repair heuristics were written
    pl = page("Wałęsa v Gdańsk Shipyard", "<p>Bogusław Wałęsa złożył apelację do sądu w Łodzi; „wyrok” z dnia 5 maja – art. 12 § 3.</p>")
    hu = page("Kovács Árpád ügye", "<p>Kovács Árpád és Őri Ferenc szerint a „szerződés” – 12. § (3) bekezdés – érvénytelen. Tűzoltó utca, Győr.</p>")
    fr = page("Françoise Müller c. Société Générale", "<p>Mme Françoise Müller, señor Núñez et l’œuvre de Gaëtan Éluard : « conditions générales » – art. 5 § 2… ©</p>")
    sk = page("Žilina v Hrubý", "<p>Ľudovít Štúr a Dušan Hrubý podali žalobu; „rozsudok“ podľa § 7 ods. 2 – ťažkosti s ňou nemal.</p>")
    HPL = ["Bogusław Wałęsa", "Łodzi", "„wyrok”", "art. 12 § 3"]
    HHU = ["Kovács Árpád", "Őri Ferenc", "„szerződés”", "12. § (3)"]
    HFR = ["Françoise Müller", "señor Núñez", "l’œuvre de Gaëtan Éluard", "« conditions générales »", "art. 5 § 2…"]
    HSK = ["Ľudovít Štúr", "Dušan Hrubý", "„rozsudok“", "§ 7 ods. 2", "ťažkosti s ňou"]
    add("heldout-pl-cp1250-no-label", "heldout", "Polish windows-1250, no label", pl.encode("cp1250"), "text/html", HPL)
    add("heldout-hu-cp1250-as-utf8", "heldout", "Hungarian windows-1250 labelled utf-8", hu.encode("cp1250"), "text/html; charset=utf-8", HHU)
    add("heldout-fr-cp1252-no-label", "heldout", "French/Spanish windows-1252, no label", fr.encode("cp1252"), "text/html", HFR)
    add("heldout-fr-double-utf8", "heldout", "French/Spanish double-encoded", mojibake(fr).encode("utf-8"), "text/html; charset=utf-8", HFR)
    add("heldout-sk-cp1250-as-latin1", "heldout", "Slovak windows-1250 labelled iso-8859-1", sk.encode("cp1250"), "text/html; charset=iso-8859-1", HSK)
    return c


CASES = build_cases()
BY_ID = {c["id"]: c for c in CASES}


def index_html():
    items = "".join(f'<li><a href="/case/{c["id"]}">{c["id"]}</a></li>' for c in CASES if c["klass"] != "document")
    docs = "".join(f'<li><a href="/doc/{c["id"]}">{c["id"]}</a></li>' for c in CASES if c["klass"] == "document")
    return ("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Search results</title></head><body><h1>Search results: Dvořák, Müller, Séan Ó Súilleabháin</h1>"
            f"<ul>{items}</ul><h2>Documents</h2><ul>{docs}</ul></body></html>").encode("utf-8")


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def do_GET(self):
        p = self.path.split("?")[0]
        if p == "/":
            return self.send(200, "text/html; charset=utf-8", index_html())
        for pre in ("/case/", "/doc/"):
            if p.startswith(pre) and p[len(pre):] in BY_ID:
                c = BY_ID[p[len(pre):]]
                return self.send(200, c["ctype"], c["body"])
        self.send(404, "text/plain", b"not found")

    def send(self, code, ctype, body):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *a):
        pass


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
    print(json.dumps({"port": srv.server_address[1]}), flush=True)
    srv.serve_forever()
