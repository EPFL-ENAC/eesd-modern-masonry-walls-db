"""Benchmark the contribution upload: one server process per run.

A copy of the site's backend/bench/run.py (branch feat/streaming-import), with
three changes, to measure the Rust server the same way as the Python one:
--backend sets the folder the server command runs in (and the Docker mounts);
--docker-cmd sets the command of the Docker image; peak_tmp_all_mib adds the
peak size of all the files under TMPDIR: the files there, plus the open files
already deleted, as Starlette's upload spools (peak_tmp_mib counts only the
files that the server holds open); in Docker, vm_hwm_mib adds the
peak resident memory of the server process (VmHWM of PID 1), without the
page cache that the cgroup's memory.peak also counts.

    python bench/run.py DATASETS [options]

DATASETS is the output folder of bench/make_datasets.py. For each dataset,
form (folder: one part per file; zip: one part) and route, the runner starts
the server, posts the upload like the browser does, stops the server, and
writes one CSV row: HTTP status, peak RSS, wall time, peak temp disk, bytes
the fake LFS server received.

The server is any command that serves /validate and /contributions on {port}
and reads these environment variables: LFS_URL, LFS_TOKEN_URL,
LFS_CLIENT_ID, LFS_CLIENT_SECRET (the fake LFS server of this runner),
TMPDIR, BENCH_LIMITS. The default command is bench/server.py, the Python
backend. With --docker IMAGE, the runner starts the image under each
--memory limit instead, with bench/ and the test fixtures mounted.

This file imports no backend code: it measures any implementation.
"""

import argparse
import csv
import datetime
import hashlib
import json
import os
import shlex
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import httpx

BACKEND = Path(__file__).resolve().parent.parent
CONTRIBUTOR = {"name": "Bench", "email": "bench@example.org", "institution": "Lab"}
FIELDS = [
    "dataset", "tests", "form", "parts", "upload_mib", "route", "limits",
    "server", "memory_limit", "status", "outcome", "peak_rss_mib", "wall_s",
    "peak_tmp_mib", "peak_tmp_all_mib", "vm_hwm_mib", "lfs_objects", "lfs_mib", "detail",
]  # fmt: skip


class FakeLfs(ThreadingHTTPServer):
    """Token endpoint and Git LFS batch API (basic transfer, with verify).
    It hashes each object, checks the SHA256 and drops the bytes."""

    daemon_threads = True

    def __init__(self):
        super().__init__(("0.0.0.0", 0), LfsHandler)
        self.lock = threading.Lock()
        self.reset()

    def reset(self) -> None:
        self.objects = 0
        self.received = 0
        self.errors: list[str] = []


class LfsHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server: FakeLfs

    def log_message(self, *args) -> None:
        pass

    def answer(self, code: int, body: dict | None = None) -> None:
        data = json.dumps(body or {}).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/vnd.git-lfs+json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def body(self) -> bytes:
        return self.rfile.read(int(self.headers.get("Content-Length", 0)))

    def do_POST(self) -> None:
        data = self.body()
        if self.path == "/token":
            self.answer(200, {"access_token": "bench"})
        elif self.path == "/lfs/objects/batch":
            base = f"http://{self.headers['Host']}/lfs"
            objects = [
                {
                    **o,
                    "actions": {
                        "upload": {"href": f"{base}/upload/{o['oid']}"},
                        "verify": {"href": f"{base}/verify"},
                    },
                }
                for o in json.loads(data)["objects"]
            ]
            self.answer(200, {"transfer": "basic", "objects": objects})
        elif self.path == "/lfs/verify":
            self.answer(200)
        else:
            self.answer(404)

    def do_PUT(self) -> None:
        oid = self.path.rsplit("/", 1)[-1]
        left = int(self.headers.get("Content-Length", 0))
        h, size = hashlib.sha256(), left
        while left:
            chunk = self.rfile.read(min(left, 2**20))
            if not chunk:
                break
            h.update(chunk)
            left -= len(chunk)
        with self.server.lock:
            if h.hexdigest() != oid:
                self.server.errors.append(f"bad sha256 for {oid}")
            self.server.objects += 1
            self.server.received += size
        self.answer(200)


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_port(port: int, proc: subprocess.Popen, timeout: float = 120) -> None:
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if proc.poll() is not None:
            raise RuntimeError(f"server exited with {proc.returncode}")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=1):
                return
        except OSError:
            time.sleep(0.2)
    raise RuntimeError("server did not open its port")


class TmpSampler(threading.Thread):
    """Peak bytes of the regular files that `pid` holds open under `tmpdir`.
    Starlette spools each upload part to a file that it deletes at once, so
    `du` sees nothing: lsof lists the open files, deleted or not."""

    def __init__(self, pid: int, tmpdir: str):
        super().__init__(daemon=True)
        self.pid, self.tmpdir = pid, os.path.realpath(tmpdir)
        self.peak = 0
        self.peak_all = 0
        self.done = threading.Event()

    def sample(self, deleted_only: bool = False) -> int:
        out = subprocess.run(
            ["lsof", "-n", "-P", "-p", str(self.pid), "-Ftsn"],
            capture_output=True,
            text=True,
        ).stdout
        total, kind, size = 0, "", 0
        for line in out.splitlines():
            tag, value = line[:1], line[1:]
            if tag == "f":
                kind, size = "", 0
            elif tag == "t":
                kind = value
            elif tag == "s":
                size = int(value)
            elif tag == "n" and kind == "REG":
                path = os.path.realpath(value.split(" (")[0])
                gone = not os.path.exists(path)
                if path.startswith(self.tmpdir) and (gone or not deleted_only):
                    total += size
        return total

    def du(self) -> int:
        total = 0
        for root, _, names in os.walk(self.tmpdir):
            for n in names:
                try:
                    total += os.lstat(os.path.join(root, n)).st_size
                except OSError:
                    pass
        return total

    def run(self) -> None:
        while not self.done.is_set():
            self.peak = max(self.peak, self.sample())
            self.peak_all = max(self.peak_all, self.du() + self.sample(True))
            self.done.wait(0.1)


def parts(path: Path, form: str) -> list:
    if form == "zip":
        return [("files", (path.name, open(path, "rb"), "application/zip"))]
    return [
        ("files", (f"{path.name}/{p.relative_to(path).as_posix()}", open(p, "rb")))
        for p in sorted(path.rglob("*"))
        if p.is_file()
    ]


def post(port: int, route: str, path: Path, form: str) -> tuple[int, str]:
    files = parts(path, form)
    data = CONTRIBUTOR if route == "contributions" else None
    try:
        with httpx.Client(timeout=1800) as c:
            r = c.post(f"http://127.0.0.1:{port}/{route}", data=data, files=files)
    except httpx.HTTPError as e:
        return 0, f"{type(e).__name__}: connection lost"
    finally:
        for _, (_, f, *_) in files:
            f.close()
    try:
        body = r.json()
    except ValueError:
        return r.status_code, r.text[:200]
    if "id" in body:
        return r.status_code, f"id {body['id']}"
    if "detail" in body:
        return r.status_code, str(body["detail"])[:200]
    errors = [i for i in body.get("issues", []) if i.get("severity") == "error"]
    if errors:
        i = errors[0]
        return r.status_code, f"{len(errors)} errors: {i.get('file')}: {i['message']}"
    return r.status_code, f"valid={body.get('valid')}, {len(body['issues'])} warnings"


def outcome(route: str, status: int, lfs_bytes: int, oom: bool) -> str:
    if oom:
        return "oom"
    if route == "contributions":
        return "pass" if status == 201 and lfs_bytes > 0 else "refused"
    return "pass" if status == 200 else "refused"


def run_local(args, lfs: FakeLfs, env: dict, run: dict, path: Path) -> dict:
    port = free_port()
    with tempfile.TemporaryDirectory(prefix="bench-tmp-") as tmpdir:
        cmd = [a.format(port=port) for a in shlex.split(args.server_cmd)]
        proc = subprocess.Popen(cmd, cwd=args.backend, env={**env, "TMPDIR": tmpdir})
        try:
            wait_port(port, proc)
            sampler = TmpSampler(proc.pid, tmpdir)
            sampler.start()
            start = time.monotonic()
            status, detail = post(port, run["route"], path, run["form"])
            wall = time.monotonic() - start
            sampler.done.set()
            sampler.join()
        finally:
            proc.terminate()
        _, code, usage = os.wait4(proc.pid, 0)
        proc.returncode = code
    # ru_maxrss: bytes on macOS, KiB on Linux.
    scale = 1 if sys.platform == "darwin" else 1024
    oom = status == 0
    return {
        **run,
        "status": status,
        "outcome": outcome(run["route"], status, lfs.received, oom),
        "peak_rss_mib": round(usage.ru_maxrss * scale / 2**20, 1),
        "wall_s": round(wall, 2),
        "peak_tmp_mib": round(sampler.peak / 2**20, 1),
        "peak_tmp_all_mib": round(sampler.peak_all / 2**20, 1),
        "detail": detail,
    }


def docker(*args: str) -> str:
    return subprocess.run(
        ["docker", *args], capture_output=True, text=True, check=False
    ).stdout.strip()


def run_docker(args, lfs: FakeLfs, env: dict, run: dict, path: Path) -> dict:
    port, name = free_port(), f"bench-{os.getpid()}-{free_port()}"
    lfs_host = f"http://host.docker.internal:{lfs.server_address[1]}"
    mem = run["memory_limit"]
    cmd = ["docker", "run", "-d", "--name", name, "-p", f"127.0.0.1:{port}:8000"]
    cmd += ["--memory", mem, "--memory-swap", mem]
    cmd += ["--add-host", "host.docker.internal:host-gateway"]
    for sub in ("bench", "tests/fixtures"):
        if (args.backend / sub).is_dir():
            cmd += ["-v", f"{args.backend / sub}:/app/{sub}:ro"]
    for key, value in {
        **{k: v for k, v in env.items() if k.startswith(("LFS_", "BENCH_"))},
        "LFS_URL": f"{lfs_host}/lfs",
        "LFS_TOKEN_URL": f"{lfs_host}/token",
    }.items():
        cmd += ["-e", f"{key}={value}"]
    cmd += [args.docker, *shlex.split(args.docker_cmd)]
    subprocess.run(cmd, check=True, capture_output=True)
    try:
        proc = subprocess.Popen(["docker", "wait", name], stdout=subprocess.DEVNULL)
        wait_port(port, proc)
        # The port opens before uvicorn listens (docker-proxy): wait for HTTP.
        for _ in range(300):
            try:
                httpx.get(f"http://127.0.0.1:{port}/openapi.json", timeout=1)
                break
            except httpx.HTTPError:
                time.sleep(0.2)
        start = time.monotonic()
        status, detail = post(port, run["route"], path, run["form"])
        wall = time.monotonic() - start
        time.sleep(0.5)
        peak = docker("exec", name, "cat", "/sys/fs/cgroup/memory.peak")
        status_1 = docker("exec", name, "cat", "/proc/1/status")
        hwm = [line.split()[1] for line in status_1.splitlines() if line.startswith("VmHWM:")]
        oom = docker("inspect", "-f", "{{.State.OOMKilled}}", name) == "true"
        proc.terminate()
    finally:
        docker("rm", "-f", name)
    return {
        **run,
        "status": status,
        "outcome": outcome(run["route"], status, lfs.received, oom),
        "peak_rss_mib": round(int(peak) / 2**20, 1) if peak.isdigit() else "",
        "wall_s": round(wall, 2),
        "peak_tmp_mib": "",
        "peak_tmp_all_mib": "",
        "vm_hwm_mib": round(int(hwm[0]) / 1024, 1) if hwm else "",
        "detail": ("OOMKilled; " if oom else "") + detail,
    }


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("datasets", type=Path, help="output folder of make_datasets.py")
    p.add_argument("--n", default="1,10,20,50,80", help="test counts, e.g. 1,10")
    p.add_argument("--forms", default="folder,zip")
    p.add_argument("--routes", default="validate,contributions")
    p.add_argument("--limits", default="default", help="default, lifted or both")
    p.add_argument(
        "--server-cmd",
        default=f"{shlex.quote(sys.executable)} bench/server.py {{port}}",
        help="command that starts the server on {port}, run in backend/",
    )
    p.add_argument(
        "--backend", type=Path, default=BACKEND, help="folder the server runs in"
    )
    p.add_argument(
        "--docker-cmd",
        default="python bench/server.py 8000",
        help="command of the Docker image, serving on port 8000",
    )
    p.add_argument("--server-name", default="python-baseline", help="CSV label")
    p.add_argument("--docker", metavar="IMAGE", help="run this image instead")
    p.add_argument("--memory", default="256m,512m,1g", help="Docker memory limits")
    p.add_argument("--out", type=Path, help="CSV file (appended to)")
    args = p.parse_args()

    sizes = {}
    with open(args.datasets / "datasets.csv") as f:
        for row in csv.DictReader(f):
            sizes[row["dataset"], row["form"]] = row
    lfs = FakeLfs()
    threading.Thread(target=lfs.serve_forever, daemon=True).start()
    lfs_url = f"http://127.0.0.1:{lfs.server_address[1]}"
    env = {
        **os.environ,
        "LFS_URL": f"{lfs_url}/lfs",
        "LFS_TOKEN_URL": f"{lfs_url}/token",
        "LFS_CLIENT_ID": "lfs:bench:write",
        "LFS_CLIENT_SECRET": "bench",
    }
    limits = ["default", "lifted"] if args.limits == "both" else [args.limits]
    memories = args.memory.split(",") if args.docker else [""]
    out = args.out or BACKEND / "bench" / "results" / (
        f"run-{datetime.date.today().isoformat()}.csv"
    )
    out.parent.mkdir(parents=True, exist_ok=True)
    new = not out.exists()
    with open(out, "a", newline="") as f:
        writer = csv.DictWriter(f, FIELDS)
        if new:
            writer.writeheader()
        for lim in limits:
            for n in args.n.split(","):
                for form in args.forms.split(","):
                    name = f"n{n}"
                    path = args.datasets / (f"{name}.zip" if form == "zip" else name)
                    size = sizes[name, form]
                    for route in args.routes.split(","):
                        for mem in memories:
                            lfs.reset()
                            run = {
                                "dataset": name,
                                "tests": n,
                                "form": form,
                                "parts": size["parts"],
                                "upload_mib": round(int(size["bytes"]) / 2**20, 1),
                                "route": route,
                                "limits": lim,
                                "server": args.server_name,
                                "memory_limit": mem,
                            }
                            run_env = {**env, "BENCH_LIMITS": lim}
                            go = run_docker if args.docker else run_local
                            row = go(args, lfs, run_env, run, path)
                            row["lfs_objects"] = lfs.objects
                            row["lfs_mib"] = round(lfs.received / 2**20, 1)
                            if lfs.errors:
                                row["detail"] += f"; LFS: {lfs.errors[0]}"
                            writer.writerow(row)
                            f.flush()
                            print(
                                f"{lim} {name} {form} {route} {mem} -> "
                                f"{row['status']} {row['outcome']} "
                                f"rss={row['peak_rss_mib']} t={row['wall_s']} "
                                f"tmp={row['peak_tmp_mib']} lfs={row['lfs_mib']} "
                                f"{row['detail'][:80]}",
                                flush=True,
                            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
