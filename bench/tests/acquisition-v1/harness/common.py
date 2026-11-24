"""Shared helpers: start a fixture server on an ephemeral localhost port, run a tool with limits, normalise text."""
import json, os, re, resource, subprocess, sys, threading, time, unicodedata, signal
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
WEBFOLD = os.environ.get("WEBFOLD_BIN", "webfold")


class Server:
    """Run `python fixtures/<name>.py [args]`; the fixture prints one JSON line {"port": N} then serves on 127.0.0.1 only."""

    def __init__(self, script, *args):
        self.cmd = [sys.executable, "-I", str(ROOT / "fixtures" / script), *map(str, args)]

    def __enter__(self):
        self.p = subprocess.Popen(self.cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        line = self.p.stdout.readline()
        self.port = json.loads(line)["port"]
        self.base = f"http://127.0.0.1:{self.port}"
        return self

    def __exit__(self, *a):
        self.p.terminate()
        try:
            self.p.wait(5)
        except Exception:
            self.p.kill()


def run(cmd, timeout=60, max_mem_mb=2048, max_out_mb=64, kill_out_mb=256, cwd=None, env=None, stdin=None):
    """Run a command under wall-clock, address-space and output limits. Keeps the first `max_out_mb` of stdout, counts the
    rest, and kills the process group when output passes `kill_out_mb` or the wall clock passes `timeout`.
    Returns dict(rc, out(bytes), out_len, err, secs, peak_kb (RSS of the whole process group, sampled 10 Hz), timeout, out_killed)."""
    def lim():
        os.nice(10)
        if max_mem_mb:
            resource.setrlimit(resource.RLIMIT_AS, (max_mem_mb << 20, max_mem_mb << 20))
        resource.setrlimit(resource.RLIMIT_FSIZE, (max_out_mb << 20, max_out_mb << 20))
        os.setsid()
    t0 = time.time()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, preexec_fn=lim, cwd=cwd, env=env,
                         stdin=subprocess.DEVNULL if stdin is None else subprocess.PIPE)
    st = dict(peak=0, out=bytearray(), n=0, err=bytearray(), killed=False)
    stop = threading.Event()

    def kill():
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except Exception:
            p.kill()

    def sample():
        while not stop.is_set():
            tot = 0
            for d in os.listdir("/proc"):
                if d.isdigit():
                    try:
                        f = open(f"/proc/{d}/stat").read().rsplit(")", 1)[1].split()
                        if int(f[2]) == p.pid:
                            tot += int(open(f"/proc/{d}/statm").read().split()[1]) * 4
                    except Exception:
                        pass
            st["peak"] = max(st["peak"], tot)
            stop.wait(0.1)

    def rd_out():
        while True:
            b = p.stdout.read(1 << 16)
            if not b:
                break
            st["n"] += len(b)
            if len(st["out"]) < (max_out_mb << 20):
                st["out"] += b
            if st["n"] > (kill_out_mb << 20):
                st["killed"] = True
                kill()
                break

    def rd_err():
        while True:
            b = p.stderr.read(1 << 14)
            if not b:
                break
            st["err"] += b
            del st["err"][:-4000]
    ths = [threading.Thread(target=f, daemon=True) for f in (sample, rd_out, rd_err)]
    for t in ths:
        t.start()
    timed_out = False
    try:
        if stdin is not None:
            p.stdin.write(stdin)
            p.stdin.close()
        p.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        timed_out = True
        kill()
        p.wait()
    except BrokenPipeError:
        p.wait()
    for t in ths[1:]:
        t.join(5)
    stop.set()
    ths[0].join()
    kill()  # reap stragglers in the group
    return dict(rc=p.returncode, out=bytes(st["out"]), out_len=st["n"], err=bytes(st["err"]).decode("utf8", "replace"),
                secs=round(time.time() - t0, 3), peak_kb=st["peak"], timeout=timed_out, out_killed=st["killed"])


_MD_ESC = re.compile(r"\\([\\`*_{}\[\]()#+\-.!|<>~$&\"'=])")


def norm(s: str) -> str:
    """NFC, remove markdown backslash-escapes, collapse whitespace. Nothing else: no case folding, no quote folding."""
    s = unicodedata.normalize("NFC", s)
    s = _MD_ESC.sub(r"\1", s)
    return re.sub(r"\s+", " ", s)


def write_json(path, obj):
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_text(json.dumps(obj, indent=1, ensure_ascii=False, sort_keys=True) + "\n", encoding="utf8")
