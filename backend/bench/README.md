# Upload benchmark

This benchmark measures the contribution upload as a function of its size:
upload, check, WebP web versions, Git LFS upload, commit. Each run records
the HTTP status and the peak memory of the server. It also records the wall
time, the peak temporary disk and the bytes sent to Git LFS.

It needs no network. GitHub is an in-memory `FakeRepo`. The runner starts a
fake LFS server (token, `batch`, `PUT`, `verify`) that hashes each object and drops
it. The reference dataset is the test fixtures. All the rest is the
production code: `BodyLimit`, the library's upload reading, the validator,
`PhotoSink` and its WebP web versions, `LfsStore`.

## Run it

1. Build the submissions from one real submission folder (10 tests). This
   writes `nN/` (folder form), `nN.zip` (zip form) and `datasets.csv`:

   ```sh
   make bench-data BENCH_SOURCE=<submission folder> BENCH_DATA=<output folder>
   ```

2. Run the benchmark. Each run starts a new server process, so each peak is
   clean. The rows go to `bench/results/run-<date>.csv`:

   ```sh
   make bench BENCH_DATA=<output folder>
   make bench BENCH_DATA=<output folder> BENCH_ARGS="--limits lifted --n 20,50"
   ```

3. Run it under Docker memory limits. Build the image first
   (`docker build -t eesd-backend:bench .`). The runner mounts `bench/` and
   the fixtures into the container:

   ```sh
   make bench BENCH_DATA=<output folder> \
     BENCH_ARGS="--docker eesd-backend:bench --memory 256m,512m,1g --routes contributions"
   ```

`python bench/run.py --help` lists all the options.

### The submissions

Test i of N is source test i mod 10. Copy k ≥ 2 adds `_rk` to the specimen
name, in the Database row and in each file name. Each photo copy gets a JPEG
comment with its new name, so its SHA256 differs: without it, the LFS store
sends each photo once and the LFS bytes stay flat. The pixels do not change,
so all copies of one photo have the same WebP web versions, and the LFS store
sends those once. The source data has duplicate photos too (some tests share
the same setup photo), so N=10 sends 72 objects, not 120.

### Limits

- `--limits default` keeps the production caps: 500 files, 50 MiB per file,
  200 MiB in total (library), 201 MiB per request body (`BodyLimit`).
- `--limits lifted` raises them to 100 000 files and 4 GiB in
  `bench/server.py` only, to see how memory grows past them.

### Measure another implementation

The runner imports no backend code. Give it a command that starts your server
on `{port}`, run in `backend/`:

```sh
python bench/run.py <output folder> --server-name rust \
  --server-cmd "../rust/target/release/contrib --port {port}"
```

The server must:

- serve `POST /validate` and `POST /contributions` (multipart, field `files`).
- send the photos to `LFS_URL`, with a token from `LFS_TOKEN_URL`
  (`LFS_CLIENT_ID`, `LFS_CLIENT_SECRET`).
- write its temporary files in `TMPDIR`.
- open no network connection to GitHub. Give it its own in-memory
  repository. Its `dev` branch holds `tests/fixtures/gitattributes` as
  `.gitattributes`.
- If it has upload caps, follow `BENCH_LIMITS` (`default` or `lifted`).

Run the command directly, not through `uv run` or `cargo run`. The peak RSS
comes from `wait4()` on the process that the runner starts.

## What each column means

- `peak_rss_mib`: local runs, the peak resident memory of the server process
  (`wait4()`). Docker runs, the cgroup `memory.peak` of the container. That
  includes the page cache of the temporary files, as in Kubernetes.
- `peak_tmp_mib`: the largest total size of the files that the server holds
  open in `TMPDIR`, sampled with `lsof` about every 0.2 s. `du` sees
  nothing: Starlette deletes each spooled file at once and keeps it open.
  The files live only while the body is read. If that takes less than a few
  tenths of a second, the value is lower than the real peak. Not measured
  under Docker.
- `lfs_objects`, `lfs_mib`: the objects and bytes that the fake LFS server
  received.
- `outcome`: `pass` (201 with LFS bytes, or 200 for `/validate`), `refused`
  (a 4xx), `oom` (the container was OOMKilled or the connection dropped).

## Baseline, 2026-12-10

Python backend of `feat/data-76-columns` (enacit4r-contrib 0.7.0). Local runs
used Python 3.13 on an Apple M4 Pro Mac. Docker runs used the image of
`backend/Dockerfile` (Python 3.12, linux/arm64) on Docker Desktop. Full data:
[results/baseline-2026-12-10.csv](results/baseline-2026-12-10.csv).

The commands, with `D` the output folder of `make bench-data`:

```sh
OUT=bench/results/baseline-2026-12-10.csv
uv run python bench/run.py $D --n 1,3,4,10,14,15,20,50,80 --out $OUT
uv run python bench/run.py $D --n 1,10,20,50,80 --limits lifted --out $OUT
DOCKER="--routes contributions --docker eesd-backend:bench --server-name python-baseline-docker --out $OUT"
uv run python bench/run.py $D $DOCKER --n 1,3,4,10,14 --forms folder --memory 256m,384m,512m,768m,1g
uv run python bench/run.py $D $DOCKER --n 1,3,4 --forms zip --memory 256m,384m,512m
uv run python bench/run.py $D $DOCKER --n 10,14,15,80 --forms zip --memory 256m
uv run python bench/run.py $D $DOCKER --n 15,80 --forms folder --memory 256m
uv run python bench/run.py $D $DOCKER --n 10,20,50,80 --limits lifted --memory 1g,2g,4g,8g
uv run python bench/run.py $D $DOCKER --n 10,20 --limits lifted --memory 384m,512m,768m
```

### What the baseline shows

- Production has 256 MiB. Under Docker, a folder of 4 tests (59 MiB) is
  OOMKilled at 256 MiB. The demo upload (10 tests, 139 MiB) needs 384 MiB. The
  largest folder that the caps let in (14 tests, 198 MiB) needs 512 MiB.
- The zip form gets 400 from 4 tests (57 MiB). The 50 MiB cap per file
  applies to the zip part itself, so a zip holds 3 tests at most.
- From 15 tests (213 MiB), both forms get 413. `BodyLimit` reads the
  Content-Length and answers before it reads the body.
- Two caps never cut first: the library's 200 MiB total and its 500 files.
  `BodyLimit` refuses before the total cap. The file cap cuts at 24
  tests, and `BodyLimit` refuses those first. The caps on the files inside a zip are not reachable either: the
  zip part is capped at 50 MiB.
- Starlette spools a whole part to disk before the 50 MiB check reads it. A
  192 MiB zip fills about 170 MiB of temporary disk, then gets 400. At
  256 MiB this refused zip takes the container to its limit (cgroup peak
  256 MiB, mostly page cache), but it was not OOMKilled.
- Memory grows with N. Under Docker, the folder form takes about 220 MiB for
  1 test, then 15 to 21 MiB more per test up to 20 tests. The zip form takes
  about twice as much: the zip and its extracted files are both in memory.
- Time grows with N: about 1.5 s per test on the Mac, 1.9 s under Docker. The
  WebP web versions take most of it.
- The LFS bytes are not linear in N. The source has duplicate photos, and the
  first 10 tests send 60.7 MiB. Each copy has a new tag, so each further 10
  tests send about 138 MiB.
- The Mac RSS is not the Linux RSS. On the Mac it is higher for small uploads
  (the allocator) and lower for large ones (memory compression). Use the
  Docker numbers to size the production limit.
- The Docker peak includes the page cache of the temporary files. With a
  larger limit, the kernel keeps more cache, so the peak can be higher than
  what the upload needs (80 tests, zip: 4096 MiB at 4g, 4451 MiB at 8g). When
  a passing run shows a peak equal to its limit, the pass is marginal (50
  tests, folder: 1024 MiB at 1g, 1472 MiB at 2g).
- The peak temporary disk of the folder form is not usable for N ≤ 4. The
  spooled files live only while the body is read, about 0.1 s, and `lsof`
  misses them.

### Local runs

Local, `/contributions`, limits `default` (peak RSS of `/validate` in the last column):

| N | form | size | files | status | peak RSS | time | peak temp disk | LFS sent | `/validate` RSS |
|---|---|---|---|---|---|---|---|---|---|
| 1 | folder | 14.6 MiB | 24 | 201 | 400.6 MiB | 1.69 s | 4.3 MiB | 16.5 MiB (12 objects) | 93.0 MiB |
| 1 | zip | 14.2 MiB | 1 zip | 201 | 419.2 MiB | 1.6 s | 10.1 MiB | 16.5 MiB (12 objects) | 132.9 MiB |
| 3 | folder | 44.2 MiB | 66 | 201 | 416.3 MiB | 4.52 s | 6.1 MiB | 24.7 MiB (24 objects) | 125.9 MiB |
| 3 | zip | 42.9 MiB | 1 zip | 201 | 458.8 MiB | 4.51 s | 4.7 MiB | 24.7 MiB (24 objects) | 221.6 MiB |
| 4 | folder | 58.9 MiB | 87 | 201 | 459.4 MiB | 6.08 s | 3.4 MiB | 28.7 MiB (30 objects) | 140.0 MiB |
| 4 | zip | 57.2 MiB | 1 zip | 400 (File too large: n4.zip) | 123.0 MiB | 0.08 s | 9.2 MiB | 0.0 MiB (0 objects) | 120.9 MiB |
| 10 | folder | 139.2 MiB | 213 | 201 | 501.5 MiB | 14.49 s | 124.8 MiB | 60.7 MiB (72 objects) | 227.5 MiB |
| 10 | zip | 134.8 MiB | 1 zip | 400 (File too large: n10.zip) | 123.3 MiB | 0.15 s | 10.5 MiB | 0.0 MiB (0 objects) | 122.6 MiB |
| 14 | folder | 198.1 MiB | 297 | 201 | 457.0 MiB | 20.46 s | 130.9 MiB | 119.3 MiB (88 objects) | 287.8 MiB |
| 14 | zip | 192.0 MiB | 1 zip | 400 (File too large: n14.zip) | 123.9 MiB | 0.19 s | 169.9 MiB | 0.0 MiB (0 objects) | 122.2 MiB |
| 15 | folder | 212.9 MiB | 318 | 413 (Upload too large) | 70.3 MiB | 0.24 s | 0.0 MiB | 0.0 MiB (0 objects) | 70.9 MiB |
| 15 | zip | 206.3 MiB | 1 zip | 413 (Upload too large) | 69.9 MiB | 0.21 s | 0.0 MiB | 0.0 MiB (0 objects) | 70.0 MiB |
| 20 | folder | 278.5 MiB | 423 | 413 (Upload too large) | 70.6 MiB | 0.32 s | 0.0 MiB | 0.0 MiB (0 objects) | 70.2 MiB |
| 20 | zip | 269.7 MiB | 1 zip | 413 (Upload too large) | 69.9 MiB | 0.27 s | 0.0 MiB | 0.0 MiB (0 objects) | 70.4 MiB |
| 50 | folder | 696.1 MiB | 1053 | 413 (Upload too large) | 70.6 MiB | 0.78 s | 0.0 MiB | 0.0 MiB (0 objects) | 71.1 MiB |
| 50 | zip | 674.2 MiB | 1 zip | 413 (Upload too large) | 70.8 MiB | 0.65 s | 0.0 MiB | 0.0 MiB (0 objects) | 71.8 MiB |
| 80 | folder | 1113.8 MiB | 1683 | 413 (Upload too large) | 70.9 MiB | 1.19 s | 0.0 MiB | 0.0 MiB (0 objects) | 70.8 MiB |
| 80 | zip | 1078.7 MiB | 1 zip | 413 (Upload too large) | 70.4 MiB | 0.97 s | 0.0 MiB | 0.0 MiB (0 objects) | 69.9 MiB |

Local, `/contributions`, limits `lifted` (peak RSS of `/validate` in the last column):

| N | form | size | files | status | peak RSS | time | peak temp disk | LFS sent | `/validate` RSS |
|---|---|---|---|---|---|---|---|---|---|
| 1 | folder | 14.6 MiB | 24 | 201 | 423.8 MiB | 1.6 s | 8.5 MiB | 16.5 MiB (12 objects) | 93.2 MiB |
| 1 | zip | 14.2 MiB | 1 zip | 201 | 412.2 MiB | 1.59 s | 7.9 MiB | 16.5 MiB (12 objects) | 133.5 MiB |
| 10 | folder | 139.2 MiB | 213 | 201 | 503.5 MiB | 14.49 s | 132.7 MiB | 60.7 MiB (72 objects) | 227.0 MiB |
| 10 | zip | 134.8 MiB | 1 zip | 201 | 764.6 MiB | 14.55 s | 134.8 MiB | 60.7 MiB (72 objects) | 510.5 MiB |
| 20 | folder | 278.5 MiB | 423 | 201 | 639.6 MiB | 28.79 s | 259.6 MiB | 199.0 MiB (112 objects) | 372.4 MiB |
| 20 | zip | 269.7 MiB | 1 zip | 201 | 1078.0 MiB | 28.89 s | 269.7 MiB | 199.0 MiB (112 objects) | 901.0 MiB |
| 50 | folder | 696.1 MiB | 1053 | 201 | 974.7 MiB | 72.48 s | 678.8 MiB | 613.9 MiB (232 objects) | 500.6 MiB |
| 50 | zip | 674.2 MiB | 1 zip | 201 | 2085.5 MiB | 73.44 s | 674.2 MiB | 613.9 MiB (232 objects) | 1851.0 MiB |
| 80 | folder | 1113.8 MiB | 1683 | 201 | 1474.3 MiB | 116.57 s | 1086.1 MiB | 1028.8 MiB (352 objects) | 905.9 MiB |
| 80 | zip | 1078.7 MiB | 1 zip | 201 | 2370.6 MiB | 118.53 s | 1078.7 MiB | 1028.8 MiB (352 objects) | 2837.5 MiB |

### Docker runs

`/contributions` only. In the `lifted` series, the lowest limit tested is
384m for N ≤ 20. For N ≥ 50 it is 1g. A smaller limit can also pass there.
The cgroup peak is the largest of all the runs of the row.

| limits | N | form | size | runs (limit: outcome) | smallest passing limit tested | largest cgroup peak |
|---|---|---|---|---|---|---|
| default | 1 | folder | 14.6 MiB | 256m: pass, 384m: pass, 512m: pass, 768m: pass, 1g: pass | 256m | 221 MiB |
| default | 3 | folder | 44.2 MiB | 256m: pass, 384m: pass, 512m: pass, 768m: pass, 1g: pass | 256m | 253 MiB |
| default | 4 | folder | 58.9 MiB | 256m: oom, 384m: pass, 512m: pass, 768m: pass, 1g: pass | 384m | 269 MiB |
| default | 10 | folder | 139.2 MiB | 256m: oom, 384m: pass, 512m: pass, 768m: pass, 1g: pass | 384m | 356 MiB |
| default | 14 | folder | 198.1 MiB | 256m: oom, 384m: oom, 512m: pass, 768m: pass, 1g: pass | 512m | 457 MiB |
| default | 15 | folder | 212.9 MiB | 256m: 413 | refused | 56 MiB |
| default | 80 | folder | 1113.8 MiB | 256m: 413 | refused | 59 MiB |
| default | 1 | zip | 14.2 MiB | 256m: pass, 384m: pass, 512m: pass | 256m | 220 MiB |
| default | 3 | zip | 42.9 MiB | 256m: pass, 384m: pass, 512m: pass | 256m | 253 MiB |
| default | 4 | zip | 57.2 MiB | 256m: 400, 384m: 400, 512m: 400 | refused | 161 MiB |
| default | 10 | zip | 134.8 MiB | 256m: 400 | refused | 241 MiB |
| default | 14 | zip | 192.0 MiB | 256m: 400 | refused | 256 MiB |
| default | 15 | zip | 206.3 MiB | 256m: 413 | refused | 56 MiB |
| default | 80 | zip | 1078.7 MiB | 256m: 413 | refused | 59 MiB |
| lifted | 10 | folder | 139.2 MiB | 384m: pass, 512m: pass, 768m: pass, 1g: pass, 2g: pass, 4g: pass, 8g: pass | 384m | 356 MiB |
| lifted | 20 | folder | 278.5 MiB | 384m: oom, 512m: pass, 768m: pass, 1g: pass, 2g: pass, 4g: pass, 8g: pass | 512m | 621 MiB |
| lifted | 50 | folder | 696.1 MiB | 1g: pass, 2g: pass, 4g: pass, 8g: pass | 1g | 1472 MiB |
| lifted | 80 | folder | 1113.8 MiB | 1g: oom, 2g: pass, 4g: pass, 8g: pass | 2g | 2322 MiB |
| lifted | 10 | zip | 134.8 MiB | 384m: oom, 512m: pass, 768m: pass, 1g: pass, 2g: pass, 4g: pass, 8g: pass | 512m | 606 MiB |
| lifted | 20 | zip | 269.7 MiB | 384m: oom, 512m: oom, 768m: oom, 1g: pass, 2g: pass, 4g: pass, 8g: pass | 1g | 1155 MiB |
| lifted | 50 | zip | 674.2 MiB | 1g: oom, 2g: oom, 4g: pass, 8g: pass | 4g | 2803 MiB |
| lifted | 80 | zip | 1078.7 MiB | 1g: oom, 2g: oom, 4g: pass, 8g: pass | 4g | 4451 MiB |
