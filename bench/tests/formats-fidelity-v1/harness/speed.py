#!/usr/bin/env python3
"""Speed at stated quality: cold process, in-process hot, and peak memory, with success rates.

  speed.py FORMAT [--work DIR] [--files N] [--repeats R] [--label after] [--tools a,b]

Files: up to N files of the format (default 20) taken evenly across the size range of ALL the format's corpus
files (public and generated), whether or not any tool converts them. Every tool's success count on the sample
is reported next to its timings; timings cover only calls that succeeded, so a failure is never a fast call.
A tool is timed only on formats it claims (unsupported is not a failure and is not timed).
cold   one process per call (interpreter or JVM start-up, imports and read included), R repeats per file,
       pinned with taskset to one core when available; wall seconds, CPU seconds (user+system of the child,
       which does not grow when other jobs share the machine) and peak RSS (ru_maxrss)
hot    in-process: webfold's `formats_bench batch` (convert_bytes after 3 warm-ups) and the Python tools
       called in a loop after 2 warm-ups; Pandoc and LibreOffice are separate programs: no hot figure
Per tool the table gives the median over files of each file's median, the interquartile range over files,
and a bootstrap 95% confidence interval of that median (2000 resamples over files).
"""
import json, os, pathlib, platform, random, resource, shutil, statistics, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import adapters as A  # noqa: E402


def arg(n, d):
    return sys.argv[sys.argv.index(n) + 1] if n in sys.argv else d


FMT = sys.argv[1]
WORK = pathlib.Path(arg("--work", os.environ.get("FMT_WORK", "/tmp/fmt-work")))
NFILES = int(arg("--files", "20"))
REP = int(arg("--repeats", "5"))
LABEL = arg("--label", "after")
TOOLS = arg("--tools", "").split(",") if arg("--tools", "") else None
PIN = shutil.which("taskset")


def cold_call(tool, path):
    cmd = [sys.executable, "-I", str(HERE / "adapters.py"), tool, FMT, path]
    if PIN:
        cmd = [PIN, "-c", os.environ.get("PIN_CPU", "3")] + cmd
    t = time.perf_counter()
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, status, ru = os.wait4(p.pid, 0)
    dt = time.perf_counter() - t
    return os.waitstatus_to_exitcode(status), dt, ru.ru_maxrss, ru.ru_utime + ru.ru_stime


def boot_ci(xs, fn=statistics.median, n=2000, seed=1):
    rng = random.Random(seed)
    bs = sorted(fn([rng.choice(xs) for _ in xs]) for _ in range(n))
    return bs[int(0.025 * n)], bs[int(0.975 * n)]


def summarize(xs):
    if not xs:
        return None
    q = statistics.quantiles(xs, n=4) if len(xs) > 1 else [xs[0]] * 3
    lo, hi = boot_ci(xs) if len(xs) > 1 else (xs[0], xs[0])
    return {"median": statistics.median(xs), "q1": q[0], "q3": q[2], "ci95": [lo, hi], "n_files": len(xs)}


def sample_files():
    files = sorted((p for p in (WORK / "public" / FMT).iterdir() if not p.name.endswith((".md", ".native")) and ".expected." not in p.name), key=lambda p: p.stat().st_size)
    gen = ROOT / "corpus" / "generated" / FMT
    if gen.exists():
        files += sorted(p for p in gen.iterdir() if not p.name.endswith(".truth.json"))
    files = [f for f in files if f.stat().st_size > 0]
    if len(files) <= NFILES:
        return files
    idx = sorted({round(i * (len(files) - 1) / (NFILES - 1)) for i in range(NFILES)})
    return [files[i] for i in idx]


def main():
    files = sample_files()
    tools = [t for t in A.SUPPORT if FMT in A.SUPPORT[t] and (not TOOLS or t in TOOLS)]
    out = {"format": FMT, "label": LABEL, "files": [f.name for f in files], "repeats": REP, "tools": {}, "loadavg_start": os.getloadavg()}
    for t in tools:
        per_file, per_cpu, rss, ok, fail, fails = [], [], [], 0, 0, []
        for f in files:
            times, cpus, ok_f = [], [], True
            for _ in range(REP):
                rc, dt, kb, cpu = cold_call(t, str(f))
                if rc != 0:
                    ok_f = False; fails.append({"file": f.name, "exit": rc}); break
                times.append(dt); cpus.append(cpu); rss.append(kb)
            if ok_f:
                ok += 1; per_file.append(statistics.median(times)); per_cpu.append(statistics.median(cpus))
            else:
                fail += 1
        out["tools"][t] = {"supported": True, "files": len(files), "succeeded": ok, "failed": fail, "success_rate": round(ok / len(files), 4),
                           "failed_files": fails[:20], "cold_seconds": summarize(per_file), "cold_cpu_seconds": summarize(per_cpu), "peak_rss_kib": summarize(rss)}
        print(FMT, t, "cold", ok, "/", len(files), out["tools"][t]["cold_seconds"] and round(out["tools"][t]["cold_seconds"]["median"], 4), flush=True)
    # hot, webfold
    bin_ = A.WEBFOLD_BIN
    if bin_ and (not TOOLS or "webfold" in TOOLS):
        lst = WORK / "speed-list.txt"; lst.write_text("\n".join(str(f) for f in files))
        cmd = ([PIN, "-c", os.environ.get("PIN_CPU", "3")] if PIN else []) + [bin_, "batch", str(lst), str(max(REP, 7))]
        p = subprocess.run(cmd, capture_output=True, text=True)
        med, bad = [], 0
        for line in p.stdout.splitlines():
            j = json.loads(line)
            if "ns" in j:
                med.append(statistics.median(j["ns"]) / 1e9)
            else:
                bad += 1
        out["tools"]["webfold"]["hot_seconds"] = summarize(med)
        out["tools"]["webfold"]["hot_succeeded"] = len(med); out["tools"]["webfold"]["hot_failed"] = bad
    # hot, Python tools
    for t in tools:
        if t in ("webfold", "pandoc", "libreoffice", "anydoc", "tika"):
            continue
        per = []
        for f in files:
            try:
                for _ in range(2): A.convert(t, FMT, str(f))
                ts = []
                for _ in range(max(REP, 7)):
                    s = time.perf_counter(); A.convert(t, FMT, str(f)); ts.append(time.perf_counter() - s)
                per.append(statistics.median(ts))
            except Exception:  # noqa: BLE001
                pass
        out["tools"][t]["hot_seconds"] = summarize(per)
        out["tools"][t]["hot_n_files"] = len(per)
    out["loadavg_end"] = os.getloadavg()
    out["machine"] = machine()
    (ROOT / "results" / f"{FMT}.speed.{LABEL}.json").write_text(json.dumps(out, indent=1))


def machine():
    cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "?")
    vers = {}
    for name, cmd in {"pandoc": ["pandoc", "--version"], "libreoffice": ["soffice", "--version"]}.items():
        try:
            vers[name] = subprocess.run(cmd, capture_output=True, text=True).stdout.splitlines()[0]
        except Exception:  # noqa: BLE001
            pass
    import importlib.metadata as md
    for pkg in ("markitdown", "python-docx", "python-pptx", "openpyxl", "pandas", "python-calamine", "xlrd", "odfpy", "ebooklib", "striprtf", "mammoth"):
        try:
            vers[pkg] = md.version(pkg)
        except Exception:  # noqa: BLE001
            pass
    return {"cpu": cpu, "cores": os.cpu_count(), "kernel": platform.release(), "python": platform.python_version(), "versions": vers,
            "pinned_cpu": os.environ.get("PIN_CPU", "3") if PIN else None, "date": time.strftime("%Y-%m-%d")}


if __name__ == "__main__":
    main()
