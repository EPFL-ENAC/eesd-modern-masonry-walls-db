"""Benchmark the contribution upload: one server process per run.

    python bench/run.py DATASETS [options]

DATASETS is the output folder of the site's backend/bench/make_datasets.py
(branch feat/streaming-import). For each dataset, form (folder: one part per
file; zip: one part), route and memory limit, the runner starts the server,
posts the upload like the browser does, stops the server, and writes one CSV
row: HTTP status, memory, wall time, bytes the fake LFS server received, pull
requests the fake GitHub opened. --zip adds one archive that is not in
DATASETS. --repeat runs each row several times.

The runner serves three fakes on one port, and no request leaves the machine:
- /token and /lfs: the token endpoint and the Git LFS batch API. It hashes
  each object, checks the SHA256 and drops the bytes.
- /github: the GitHub REST API calls of a contribution (.gitattributes of the
  base branch, open pull requests, tree, commit, ref, pull request).
- /raw: raw.githubusercontent.com, with the files of --reference as the
  dataset of the base branch.

The server is any command that serves /healthz, /validate and /contributions
on {port} and reads the settings of the Python backend from the environment:
LFS_URL, LFS_TOKEN_URL, LFS_CLIENT_ID, LFS_CLIENT_SECRET, GITHUB_TOKEN,
CONTRIBUTIONS_REPO, CONTRIBUTIONS_BASE, CONTRIBUTIONS_MAX_* (with --limits
lifted), plus GITHUB_API_URL and GITHUB_RAW_URL, which point at the fakes.
The default command is the Rust server. With --docker IMAGE, the runner starts
the image under each --memory limit instead, with bench/ mounted at /bench.
The Python backend has no setting for the two URLs: bench/python_server.py
builds its app with them (--docker-cmd "python /bench/python_server.py 8000").

Memory in Docker, read from outside the container (the Rust images have no
shell): idle_rss_mib is VmRSS of PID 1 one second after /healthz answers,
idle_cgroup_mib is memory.current of the cgroup then, peak_rss_mib is
memory.peak of the cgroup after the request (it also counts the page cache of
the temporary files) and vm_hwm_mib is VmHWM of PID 1.

This file imports no backend code: it measures any implementation.
"""

import argparse
import base64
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

BENCH = Path(__file__).resolve().parent
BACKEND = BENCH.parent
CONTRIBUTOR = {"name": "Bench", "email": "bench@example.org", "institution": "Lab"}
FIELDS = [
    "dataset", "tests", "form", "parts", "upload_mib", "route", "limits",
    "server", "memory_limit", "run", "status", "outcome", "idle_rss_mib",
    "idle_cgroup_mib", "peak_rss_mib", "vm_hwm_mib", "wall_s", "peak_tmp_mib",
    "peak_tmp_all_mib", "lfs_objects", "lfs_mib", "pulls", "detail",
]  # fmt: skip
REPO, BASE = "bench/data", "dev"
LIFTED = 4 * 2**30
PROBE_IMAGE = "alpine:3.22"
URL = "http://fake.invalid"
SHA = "0" * 40


class FakeLfs(ThreadingHTTPServer):
    """The fakes: Git LFS (token endpoint, batch API with basic transfer and
    verify), the GitHub REST API and raw.githubusercontent.com."""

    daemon_threads = True

    def __init__(self, reference: Path, gitattributes: Path):
        super().__init__(("0.0.0.0", 0), LfsHandler)
        self.lock = threading.Lock()
        self.reference = reference
        self.gitattributes = gitattributes.read_bytes()
        self.reset()

    def reset(self) -> None:
        self.objects = 0
        self.received = 0
        self.pulls = 0
        self.committed = 0  # files in the tree requests
        self.errors: list[str] = []


class LfsHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server: FakeLfs

    def log_message(self, *args) -> None:
        pass

    def answer(self, code: int, body: dict | list | None = None) -> None:
        data = json.dumps({} if body is None else body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/vnd.git-lfs+json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def body(self) -> bytes:
        return self.rfile.read(int(self.headers.get("Content-Length", 0)))

    def do_GET(self) -> None:
        path = self.path.split("?")[0]
        raw = f"/raw/{REPO}/{BASE}/data/"
        if path.startswith(raw):
            file = self.server.reference / path.removeprefix(raw)
            data = file.read_bytes() if file.is_file() else b""
            self.send_response(200 if file.is_file() else 404)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif path == f"/github/repos/{REPO}/contents/.gitattributes":
            content = base64.b64encode(self.server.gitattributes).decode()
            self.answer(200, {"type": "file", "encoding": "base64", "content": content})
        elif path == f"/github/repos/{REPO}/pulls":
            self.answer(200, [])
        elif path == f"/github/repos/{REPO}/git/ref/heads/{BASE}":
            self.answer(200, self.ref(f"refs/heads/{BASE}"))
        else:
            self.answer(404, {"message": "Not Found"})

    def do_DELETE(self) -> None:
        self.answer(404, {"message": "Not Found"})

    @staticmethod
    def ref(name: str) -> dict:
        target = {"type": "commit", "sha": SHA, "url": URL}
        return {"ref": name, "node_id": "x", "url": URL, "object": target}

    def github(self, path: str, body: dict) -> None:
        """The calls that write. The answers hold the fields that githubkit
        requires (the Python backend parses the tree and the commit)."""
        who = {"name": "bench", "email": "bench@example.org", "date": "2026-01-01T00:00:00Z"}
        if path == "/git/trees":
            with self.server.lock:
                self.server.committed += len(body["tree"])
            self.answer(201, {"sha": SHA, "url": URL, "truncated": False, "tree": []})
        elif path == "/git/blobs":
            self.answer(201, {"sha": SHA, "url": URL})
        elif path == "/git/commits":
            commit = {
                "sha": SHA, "node_id": "x", "url": URL, "html_url": URL,
                "author": who, "committer": who, "message": body["message"],
                "tree": {"sha": SHA, "url": URL}, "parents": [],
                "verification": {
                    "verified": False, "reason": "unsigned", "signature": None,
                    "payload": None, "verified_at": None,
                },
            }  # fmt: skip
            self.answer(201, commit)
        elif path == "/git/refs":
            self.answer(201, self.ref(body["ref"]))
        elif path == "/pulls":
            with self.server.lock:
                self.server.pulls += 1
                n = self.server.pulls
            self.answer(201, {"number": n, "html_url": f"{URL}/pull/{n}"})
        else:
            self.answer(404, {"message": "Not Found"})

    def do_POST(self) -> None:
        data = self.body()
        if self.path.startswith(f"/github/repos/{REPO}/"):
            self.github(self.path.removeprefix(f"/github/repos/{REPO}"), json.loads(data))
        elif self.path == "/token":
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
            url = f"http://127.0.0.1:{port}"
            r = c.post(f"{url}/{route}", data=data, files=files)
            # The Rust server answers 202 with a job: wait for its answer.
            job = r.json().get("job") if r.status_code == 202 else None
            while job and r.is_success and r.json().get("state") != "done":
                time.sleep(0.2)
                r = c.get(f"{url}/contributions/jobs/{job}")
    except httpx.HTTPError as e:
        return 0, f"{type(e).__name__}: connection lost"
    finally:
        for _, (_, f, *_) in files:
            f.close()
    status = r.status_code
    try:
        body = r.json()
    except ValueError:
        return status, r.text[:200]
    if body.get("state") == "done":
        status, body = body["status"], body["result"]
    if "id" in body:
        return status, f"id {body['id']}"
    if "detail" in body:
        return status, str(body["detail"])[:200]
    errors = [i for i in body.get("issues", []) if i.get("severity") == "error"]
    if errors:
        i = errors[0]
        return status, f"{len(errors)} errors: {i.get('file')}: {i['message']}"
    return status, f"valid={body.get('valid')}, {len(body['issues'])} warnings"


def server_env(env: dict, host: str) -> dict:
    """The settings of the server, with the fakes at `host`."""
    keep = ("LFS_", "GITHUB_", "CONTRIBUTIONS_", "WEB_DECODE")
    return {
        **{k: v for k, v in env.items() if k.startswith(keep)},
        "LFS_URL": f"{host}/lfs",
        "LFS_TOKEN_URL": f"{host}/token",
        "GITHUB_API_URL": f"{host}/github",
        "GITHUB_RAW_URL": f"{host}/raw",
    }


def outcome(route: str, status: int, lfs: FakeLfs, oom: bool) -> str:
    if oom:
        return "oom"
    if route == "contributions":
        done = status == 201 and lfs.received > 0 and lfs.pulls == 1
        return "pass" if done else "refused"
    return "pass" if status == 200 else "refused"


def run_local(args, lfs: FakeLfs, env: dict, run: dict, path: Path) -> dict:
    port = free_port()
    with tempfile.TemporaryDirectory(prefix="bench-tmp-") as tmpdir:
        cmd = [a.format(port=port) for a in shlex.split(args.server_cmd)]
        host = f"http://127.0.0.1:{lfs.server_address[1]}"
        server = {**env, **server_env(env, host), "TMPDIR": tmpdir}
        proc = subprocess.Popen(cmd, cwd=args.backend, env=server)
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
        "outcome": outcome(run["route"], status, lfs, oom),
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


def probe(name: str) -> dict[str, float]:
    """Memory of the container `name`, in MiB, read from a second container
    (the Rust images have no shell): PID 1 through the PID namespace, the
    cgroup through the cgroup tree of the Docker host."""
    cid = docker("inspect", "-f", "{{.Id}}", name)
    script = (
        "grep -E 'VmRSS|VmHWM' /proc/1/status | tr -d ':'; "
        f"cd /cg/docker/{cid} && echo peak $(cat memory.peak) && "
        "echo current $(cat memory.current)"
    )
    out = docker(
        "run", "--rm", "--pid", f"container:{name}", "--cgroupns", "host",
        "-v", "/sys/fs/cgroup:/cg:ro", PROBE_IMAGE, "sh", "-c", script,
    )  # fmt: skip
    values = {}
    for line in out.splitlines():
        key, value, *unit = line.split()
        values[key] = round(int(value) / (1024 if unit else 2**20), 1)
    return values


def run_docker(args, lfs: FakeLfs, env: dict, run: dict, path: Path) -> dict:
    port, name = free_port(), f"bench-{os.getpid()}-{free_port()}"
    host = f"http://host.docker.internal:{lfs.server_address[1]}"
    mem = run["memory_limit"]
    cmd = ["docker", "run", "-d", "--name", name, "-p", f"127.0.0.1:{port}:8000"]
    cmd += ["--memory", mem, "--memory-swap", mem]
    cmd += ["--add-host", "host.docker.internal:host-gateway"]
    cmd += ["-v", f"{BENCH}:/bench:ro"]
    for key, value in server_env(env, host).items():
        cmd += ["-e", f"{key}={value}"]
    cmd += [args.docker, *shlex.split(args.docker_cmd)]
    subprocess.run(cmd, check=True, capture_output=True)
    idle, after, status, detail, wall = {}, {}, 0, "", 0.0
    try:
        proc = subprocess.Popen(["docker", "wait", name], stdout=subprocess.DEVNULL)
        wait_port(port, proc)
        # The port opens before the server listens (docker-proxy): wait for HTTP.
        for _ in range(300):
            try:
                httpx.get(f"http://127.0.0.1:{port}/healthz", timeout=1)
                break
            except httpx.HTTPError:
                time.sleep(0.2)
        time.sleep(1)
        idle = probe(name)
        start = time.monotonic()
        status, detail = post(port, run["route"], path, run["form"])
        wall = time.monotonic() - start
        time.sleep(0.5)
        after = probe(name)
        oom = docker("inspect", "-f", "{{.State.OOMKilled}}", name) == "true"
        proc.terminate()
    finally:
        docker("rm", "-f", name)
    return {
        **run,
        "status": status,
        "outcome": outcome(run["route"], status, lfs, oom),
        "idle_rss_mib": idle.get("VmRSS", ""),
        "idle_cgroup_mib": idle.get("current", ""),
        "peak_rss_mib": after.get("peak", ""),
        "vm_hwm_mib": after.get("VmHWM", ""),
        "wall_s": round(wall, 2),
        "detail": ("OOMKilled; " if oom else "") + detail,
    }


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("datasets", type=Path, help="output folder of make_datasets.py")
    p.add_argument("--n", default="1,10", help="test counts, e.g. 1,10; '' for none")
    p.add_argument("--zip", type=Path, action="append", default=[], help="one more archive")
    p.add_argument("--forms", default="folder,zip")
    p.add_argument("--routes", default="validate,contributions")
    p.add_argument("--limits", default="default", help="default, lifted or both")
    p.add_argument("--repeat", type=int, default=1, help="runs of each row")
    p.add_argument(
        "--reference",
        type=Path,
        default=BACKEND / "tests" / "data",
        help="folder of the reference dataset (Database CSV, 01_references/)",
    )
    p.add_argument(
        "--server-cmd",
        default="target/release/eesd-import {port}",
        help="command that starts the server on {port}, run in --backend",
    )
    p.add_argument(
        "--backend", type=Path, default=BACKEND, help="folder the server runs in"
    )
    p.add_argument(
        "--docker-cmd", default="", help="command of the Docker image, on port 8000"
    )
    p.add_argument("--server-name", default="rust", help="CSV label")
    p.add_argument("--docker", metavar="IMAGE", help="run this image instead")
    p.add_argument("--memory", default="256m,512m", help="Docker memory limits")
    p.add_argument("--out", type=Path, help="CSV file (appended to)")
    args = p.parse_args()

    sizes = {}
    with open(args.datasets / "datasets.csv") as f:
        for row in csv.DictReader(f):
            sizes[row["dataset"], row["form"]] = row
    uploads = [
        (f"n{n}", form, args.datasets / (f"n{n}.zip" if form == "zip" else f"n{n}"))
        for n in filter(None, args.n.split(","))
        for form in args.forms.split(",")
    ]
    for path in args.zip:
        sizes[path.stem, "zip"] = {"parts": 1, "bytes": path.stat().st_size}
        uploads.append((path.stem, "zip", path))
    lfs = FakeLfs(args.reference, BACKEND / "gitattributes")
    threading.Thread(target=lfs.serve_forever, daemon=True).start()
    env = {
        **os.environ,
        "LFS_CLIENT_ID": "lfs:bench:write",
        "LFS_CLIENT_SECRET": "bench",
        "GITHUB_TOKEN": "bench",
        "CONTRIBUTIONS_REPO": REPO,
        "CONTRIBUTIONS_BASE": BASE,
    }
    lifted = {
        "CONTRIBUTIONS_MAX_FILES": "100000",
        "CONTRIBUTIONS_MAX_FILE_BYTES": str(LIFTED),
        "CONTRIBUTIONS_MAX_TOTAL_BYTES": str(LIFTED),
    }
    limits = ["default", "lifted"] if args.limits == "both" else [args.limits]
    memories = args.memory.split(",") if args.docker else [""]
    out = args.out or BENCH / "results" / f"run-{datetime.date.today().isoformat()}.csv"
    out.parent.mkdir(parents=True, exist_ok=True)
    new = not out.exists()
    with open(out, "a", newline="") as f:
        writer = csv.DictWriter(f, FIELDS)
        if new:
            writer.writeheader()
        for lim in limits:
            run_env = {**env, **(lifted if lim == "lifted" else {})}
            for name, form, path in uploads:
                size = sizes[name, form]
                for route in args.routes.split(","):
                    for mem in memories:
                        for n in range(1, args.repeat + 1):
                            lfs.reset()
                            run = {
                                "dataset": name,
                                "tests": name[1:] if name[1:].isdigit() else "",
                                "form": form,
                                "parts": size["parts"],
                                "upload_mib": round(int(size["bytes"]) / 2**20, 1),
                                "route": route,
                                "limits": lim,
                                "server": args.server_name,
                                "memory_limit": mem,
                                "run": n,
                            }
                            go = run_docker if args.docker else run_local
                            row = go(args, lfs, run_env, run, path)
                            row["lfs_objects"] = lfs.objects
                            row["lfs_mib"] = round(lfs.received / 2**20, 1)
                            row["pulls"] = lfs.pulls
                            if lfs.errors:
                                row["detail"] += f"; LFS: {lfs.errors[0]}"
                            writer.writerow(row)
                            f.flush()
                            print(
                                f"{args.server_name} {name} {form} {route} {mem} "
                                f"#{n} -> {row['status']} {row['outcome']} "
                                f"idle={row.get('idle_rss_mib', '')} "
                                f"peak={row['peak_rss_mib']} "
                                f"hwm={row.get('vm_hwm_mib', '')} t={row['wall_s']} "
                                f"lfs={row['lfs_mib']} pulls={lfs.pulls} "
                                f"{row['detail'][:80]}",
                                flush=True,
                            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
