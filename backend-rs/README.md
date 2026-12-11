# backend-rs: the contribution API in Rust (experiment)

This folder holds an experiment. It is not deployed and nothing calls it.
It ports the backend (`backend/`, FastAPI) to Rust, to compare the Docker
image size, the memory and the time with the same requests. It is made to
take the place of the Python backend in the dev cluster for that comparison:
see [Deployment](#deployment).

## What is ported

The routes, the settings, the order of the checks, the status codes and the
JSON bodies are those of the Python backend with `enacit4r-contrib`
(`contribution_router` with `background=True`) and `mmw-data` tools-0.4.1.

| Route | Answer |
| --- | --- |
| `GET /` | `{"name", "version"}` |
| `GET /healthz` | `{"status": "ok"}` |
| `GET /limits` | `{"max_files", "max_file_bytes", "max_total_bytes"}` |
| `POST /validate` | 200 `{"valid", "issues"}` |
| `POST /contributions` | 202 `{"job", "state": "queued"}` |
| `GET /contributions/jobs/{job}` | 200 `{"job", "state"}`, then with `"status"` and `"result"` |

### Settings

The settings come from the environment. Each name is a name of
`modernmasonrydatabase/config.py`. The service reads it in any case, as
dynaconf does: `GITHUB_TOKEN` and `github_token` are the same setting. The
defaults are the same. An empty value is the same as no value.

| `config.py` | Environment name |
| --- | --- |
| `root_path` | Not read: the routes are at `/`, and the ingress removes `/api` |
| `contributions_repo` | `CONTRIBUTIONS_REPO` |
| `contributions_base` | `CONTRIBUTIONS_BASE` |
| `dataset_path` | `DATASET_PATH` |
| `contributions_reviewers` | `CONTRIBUTIONS_REVIEWERS` |
| `contributions_max_open` | `CONTRIBUTIONS_MAX_OPEN` |
| `contributions_max_files` | `CONTRIBUTIONS_MAX_FILES` |
| `contributions_max_file_bytes` | `CONTRIBUTIONS_MAX_FILE_BYTES` |
| `contributions_max_total_bytes` | `CONTRIBUTIONS_MAX_TOTAL_BYTES` |
| `github_app_id` | `GITHUB_APP_ID` |
| `github_app_private_key` | `GITHUB_APP_PRIVATE_KEY` |
| `github_app_installation_id` | `GITHUB_APP_INSTALLATION_ID` |
| `github_token` | `GITHUB_TOKEN` |
| `lfs_url` | `LFS_URL` |
| `lfs_token_url` | `LFS_TOKEN_URL` |
| `lfs_client_id` | `LFS_CLIENT_ID` |
| `lfs_client_secret` | `LFS_CLIENT_SECRET` |

- `GITHUB_APP_PRIVATE_KEY` is the PEM text, with line ends or with the two
  characters `\n` in their place, as in Python.
- `CONTRIBUTIONS_REVIEWERS` is a list of GitHub logins with commas between
  them, as in Python.
- The three `GITHUB_APP_*` settings go together. With only one or two of
  them, the service stops at the start with a message. Python starts, and
  answers 503 on `/contributions` when there is no token.
- `GITHUB_APP_INSTALLATION_ID` and the `CONTRIBUTIONS_MAX_*` settings must be
  numbers, or the service stops at the start.
- The temporary folders go to `TMPDIR`, else to `/tmp`.

### A request

Both POST routes take the request of the site's Submit page: multipart form
fields `name`, `email`, `institution` (`orcid` and `note` are optional), or
one JSON field `contributor`, and one `files` part per file, or one archive
part.

1. Limits. A body over the total cap plus 1 MiB gets 413. A client gets 429
   after 30 requests in 60 s on `/limits`, `/validate` and
   `POST /contributions`, and after 10 contributions in one hour. The polls
   of a job do not count. The client is the last `X-Forwarded-For` entry,
   else the peer address.
2. Intake (`src/upload.rs`). Each `files` part goes to a file in a temporary
   folder while it arrives. A `.zip`, `.tar.gz` or `.tgz` part is expanded one
   entry at a time, then removed. The rules are those of
   `enacit4r_contrib.bundle.read_upload`: unsafe paths, caps, junk files, top
   folder, duplicates, files outside the template.
3. Validator (`src/validate.rs`): a port of `mmw_data.validate`. The reference
   dataset and its References CSV come from the raw URL of the base branch.
   The service keeps them for 600 s. A failed refresh keeps the old copy.
   `/validate` answers 503 when it has no copy.
4. `/contributions` only. Without GitHub credentials it answers 503. An
   invalid contributor gives 422, a refused upload gives 400, and an error
   issue of the intake gives 422 with the report. An upload that passes the
   intake becomes a job, and the answer is 202 with the id of the job. The
   job does the validator again and the next steps. See [Jobs](#jobs).
5. Photos (`src/photos.rs`), only with the LFS client credentials. Without
   them the upload skips the photos with a warning. Each photo
   (`07_fig_setup/` to `10_fig_cracks/`, JPEG or PNG) gets two WebP web
   versions, 512 px and 1920 px wide, quality 85, as `PhotoSink` makes them.
   The service does one photo at a time.
6. Git LFS (`src/lfs.rs`). The patterns come from `.gitattributes` on the
   base branch. Each tracked file is hashed and sent with the batch API: a
   new token for each batch of 20 objects, 4 uploads at a time. A photo that
   no pattern tracks stops the submission.
7. GitHub (`src/github.rs`): the branch `contrib/<id>`, one commit with the
   CSVs, the README and the LFS pointers, the pull request, the reviewers. A
   failure gives 502 and removes the branch.

The CPU work (archives, validator, photos, hashes) runs on blocking threads.

### Jobs

The service always works as the library does with `background=True`. A
proxy can cut a long request, and a submission with photos can take more
than one minute.

- `POST /contributions` answers `202 {"job": "<id>", "state": "queued"}`.
  The id is 16 bytes from the random source of the system, in URL-safe
  base64.
- `GET /contributions/jobs/{job}` answers 200 with `{"job", "state"}`. The
  state is `queued`, then `running`, then `done`. A job that is done also
  has `status` and `result`: the status code and the body of the answer
  that `POST /contributions` gave before the jobs. That is 201 with `id`
  and `url`, 422 with the report, 429 when 25 contributions (`contrib/`
  branches) wait for review, or 502 after a failure.
- A job that is unknown or that ended more than 3600 s ago gives
  `404 {"detail": "No such job"}`.
- One job runs at a time, and 5 more can wait. Over that,
  `POST /contributions` answers
  `429 {"detail": "Too many submissions wait on the server. Try again later."}`,
  removes the files, and does not count the attempt of the client.
- The job owns the temporary folder of the upload, and removes it when it
  ends, also after a failure or a panic. A job that panics is done with 502.
- The jobs are in the memory of the process. A restart loses the jobs that
  run or wait, and their polls then get 404. Use one replica.

## What differs from Python

- `GET /` answers the name and version of this crate (`eesd-import`), not
  those of the Python package.
- The keys of a JSON object come in alphabetical order.
- A part over a cap is read and dropped, and the request is read to its end
  before the 400. Python writes the whole request to disk first.
- A body over the body limit is read and dropped, up to twice the limit,
  before the 413. Python answers at once.
- A body that is not multipart is an empty form. Python also reads a
  URL-encoded form. The text of a 400 for a malformed multipart body is that
  of axum.
- The text of "Unsafe path" has Python's `repr` of the name, but a character
  over U+007F that does not print is not escaped.
- The 422 of an invalid contributor has the error list of pydantic (`type`,
  `loc`, `msg`, `input`, `ctx`). Two cases differ: an ORCID takes ASCII
  digits only (pydantic takes any Unicode digit), and the text for a
  `contributor` field that is not JSON is that of `serde_json`.
- The id of a contribution has the UTC date. Python has the local date.
- The service drops the idle clients of the contribution limit when it knows
  more than 10 000. Python keeps them all.
- A contribution is always a job. The Python backend of this branch calls
  `contribution_router` without `background=True` and answers 201 in the
  request.
- The request limit does not count `GET /contributions/jobs/{job}`.
- The settings come from the environment only. Python also reads `.env`.
  `ROOT_PATH` has no effect. With an incomplete set of `GITHUB_APP_*`
  settings, the service stops at the start (see [Settings](#settings)).
- GitHub: each tree request goes when its batch is full. A failed connection
  is tried again (see `src/github.rs`).
- Git LFS: one request can take 600 s. Python stops at 60 s. The two
  clients speak HTTP/1.1 only. Python does not ask for it: its client
  (httpx2) has `http2=False` by default. Here, the client of `reqwest` has
  `http1_only()`, because it takes HTTP/2 by default when the server has it.
- CMYK JPEG photos: refused (Pillow converts them).
- A palette PNG with transparency gives an RGBA WebP here. Python gives RGB.
- No guard on the pixel count of a photo (Pillow refuses decompression bombs).
- Two more settings, for the tests and the benchmark: `GITHUB_API_URL`
  (default `https://api.github.com`) and `GITHUB_RAW_URL` (default
  `https://raw.githubusercontent.com`). `WEB_DECODE=once` decodes each photo
  once for both web versions.

## What is not ported

- The OpenAPI document and its pages (`/openapi.json`, `/docs`, `/redoc`).
- The parts of `enacit4r-contrib` that the site does not use: the signed-in
  identity, the public state route, the table merge.

## Crates

| Step | Crate | Why |
| --- | --- | --- |
| HTTP, multipart | `axum` (multer) | Streams each part. Has a body limit. |
| GitHub, raw dataset | `reqwest` (rustls), `aws-lc-rs` | REST calls. The RS256 signature of a GitHub App token. |
| Archives | `zip`, `tar`, `flate2` | Read one entry at a time from a file. |
| JPEG decode | `mozjpeg` (libjpeg-turbo) | Decodes at 1/2, 1/4, 1/8 scale (DCT scaling), as Pillow's `draft`. Reads the APP1 marker for EXIF. |
| EXIF | `kamadak-exif` | Orientation tag. |
| PNG decode | `image` (png only) | Reads the orientation from the eXIf chunk. |
| Resize | `fast_image_resize` | Lanczos3 on 8-bit pixels. The `image` crate's resize keeps an f32 RGBA copy (16 bytes a pixel), which added about 90 MB at the peak. |
| WebP encode | `webp` (libwebp) | Lossy quality 85. `image` only writes lossless WebP. |
| LFS | `reqwest`, `sha2` | Streamed PUT with an explicit length. |

## Run

```bash
cargo test
cargo build --release
GITHUB_TOKEN=... LFS_CLIENT_ID=... LFS_CLIENT_SECRET=... target/release/eesd-import 8000
target/release/eesd-import validate FOLDER DATASET.csv [REFERENCES.csv]
target/release/eesd-import web PHOTO.jpg 1920 out.webp   # one web version
docker build -t eesd-import:static .                               # the default image
docker build -f Dockerfile.distroless -t eesd-import:distroless .
```

The tests call the routes over HTTP, against a fake GitHub, a fake LFS server
and a fake raw.githubusercontent.com (`src/api/tests.rs`). No request leaves
the machine. `tests/data/` holds the files that the tests read: the Database
CSV in full (one test sends each of its rows to the validator), 6 rows of
the References CSV, and the curves of one specimen, with 20 rows of its
force-displacement curve. `bench/run.py` serves the same folder as the
reference dataset, unless `--reference` names another one.

`bench/run.py` posts uploads to a server and measures it (see its docstring).
It serves the same fakes, so no request leaves the machine. It needs Python
with `httpx`. DATASETS is the output of the site's
`backend/bench/make_datasets.py` (branch `feat/streaming-import`).

```bash
python bench/run.py DATASETS --n 1,10          # the local Rust binary
python bench/run.py DATASETS --n 1,10 --zip SUBMISSION.zip --routes contributions \
  --repeat 2 --docker eesd-import:static --server-name rust-static
python bench/run.py DATASETS --n 1,10 --routes contributions --repeat 2 \
  --docker mmw-backend:dev --docker-cmd "python /bench/python_server.py 8000" \
  --server-name python
```

## Deployment

Nothing here deploys the service. These points were checked on 2026-12-11
for a pod that takes the place of the Python backend.

- The image listens on port 8000 and answers `GET /healthz`. The routes are
  at `/`: the ingress removes `/api`.
- The image runs as user 65532 and starts with its `CMD` only. It writes
  only under `/tmp`. Both images answered `/healthz` and a `POST /validate`
  with `docker run --read-only --tmpfs /tmp`.
- The pod gets its settings from one secret (see [Settings](#settings)).
- Use one replica: the jobs and the limits are in the memory of the process.

`Dockerfile` is the static image (musl, on `scratch`). It is the default
because the deploy workflow builds the file named `Dockerfile` of a folder,
and refuses an image that has HIGH or CRITICAL findings with a fix.

| Image | linux/amd64 build (emulation on arm64, no cache) | `trivy image --severity HIGH,CRITICAL --ignore-unfixed` (0.76.2) |
| --- | --- | --- |
| `Dockerfile` (static) | 252 s | Exit 0. Trivy finds no system and no package list in the image, so it scans nothing. |
| `Dockerfile.distroless` | 178 s | Exit 1: 2 HIGH in `gcr.io/distroless/cc-debian12` (libc6 CVE-2026-136270, libssl3 CVE-2026-84782) |

On the same day, the base image `gcr.io/distroless/cc-debian13:nonroot` had
no such finding. `Dockerfile.distroless` was not built on it.

## Results (2026-12-10, Docker Desktop on an Apple M-series, linux/arm64)

These results are from before the jobs: each `POST /contributions` answered
201 in the request. `bench/run.py` now waits for the job, with one poll each
0.2 s.

Three images: the Python backend (`backend/Dockerfile`, Alpine), this
service on distroless Debian 12 (`Dockerfile.distroless`, glibc) and this
service as a static binary on `scratch` (`Dockerfile`, musl).

| Image | `docker images` size | Content size | `docker save \| gzip` |
| --- | --- | --- | --- |
| Python | 234 MB | 45.6 MB | 45 267 780 bytes |
| Rust distroless | 66 MB | 13.9 MB | 13 688 973 bytes |
| Rust static | 18.8 MB | 5.17 MB | 5 147 846 bytes |

Each cell below is one `POST /contributions` on a new container, with the
default upload caps: run 1 / run 2. n1 and n10 hold 1 and 10 tests with
photos (15 MB and 146 MB). The real zip is one real submission
(135 MB). The three images talked to the same fakes over HTTP. The Python
image ran `bench/python_server.py`: the production app, with the GitHub
client and the dataset URL pointed at the fakes. Every run opened one pull
request on the fake GitHub. For the three images, the fake LFS server got
the same number of objects and of bytes: 12 objects (16.5 MiB) for n1, 72
objects (60.7 MiB) for n10 and for the real zip. The Python runs were made
before the last two fixes of the Rust service, in the same session.

The memory is read from outside the container. Idle is one second after
`/healthz` answers. memory.peak of the cgroup also counts the page cache of
the temporary files, which the kernel can free: at 256m, with n10 and the
real zip, it reaches the limit for the three images, and no run was killed.
VmHWM is the peak resident memory of the server process alone. The idle
memory.current of the Python image is lower than its VmRSS. The cause was
not measured.

HTTP status, run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 201 / 201 | 201 / 201 | 201 / 201 |
| n1 | folder | 512m | 201 / 201 | 201 / 201 | 201 / 201 |
| n1 | zip | 256m | 201 / 201 | 201 / 201 | 201 / 201 |
| n1 | zip | 512m | 201 / 201 | 201 / 201 | 201 / 201 |
| n10 | folder | 256m | 201 / 201 | 201 / 201 | 201 / 201 |
| n10 | folder | 512m | 201 / 201 | 201 / 201 | 201 / 201 |
| n10 | zip | 256m | 201 / 201 | 201 / 201 | 201 / 201 |
| n10 | zip | 512m | 201 / 201 | 201 / 201 | 201 / 201 |
| real zip | zip | 256m | 201 / 201 | 201 / 201 | 201 / 201 |
| real zip | zip | 512m | 201 / 201 | 201 / 201 | 201 / 201 |

Idle RSS of the server process (VmRSS, MiB), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 70.4 / 70.7 | 7.1 / 7.1 | 7.0 / 5.0 |
| n1 | folder | 512m | 70.5 / 70.3 | 7.1 / 7.1 | 5.0 / 5.0 |
| n1 | zip | 256m | 70.6 / 70.6 | 7.1 / 7.1 | 5.0 / 5.0 |
| n1 | zip | 512m | 70.3 / 70.4 | 7.1 / 7.1 | 5.0 / 5.0 |
| n10 | folder | 256m | 70.4 / 70.6 | 7.1 / 7.1 | 5.0 / 5.0 |
| n10 | folder | 512m | 70.6 / 70.3 | 7.1 / 7.1 | 5.0 / 5.0 |
| n10 | zip | 256m | 70.6 / 70.5 | 7.1 / 7.1 | 5.0 / 5.0 |
| n10 | zip | 512m | 70.3 / 70.5 | 7.1 / 7.1 | 5.0 / 5.0 |
| real zip | zip | 256m | 70.6 / 70.3 | 7.1 / 7.1 | 5.0 / 5.0 |
| real zip | zip | 512m | 70.3 / 70.4 | 7.1 / 7.1 | 5.0 / 5.0 |

Idle memory of the cgroup (memory.current, MiB), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 56.0 / 51.1 | 3.0 / 3.0 | 4.0 / 2.6 |
| n1 | folder | 512m | 50.8 / 50.9 | 3.2 / 2.6 | 2.1 / 2.4 |
| n1 | zip | 256m | 51.1 / 50.5 | 3.4 / 3.2 | 2.6 / 2.0 |
| n1 | zip | 512m | 50.6 / 50.9 | 3.4 / 3.0 | 2.4 / 2.6 |
| n10 | folder | 256m | 50.6 / 50.9 | 2.9 / 3.2 | 2.4 / 2.2 |
| n10 | folder | 512m | 50.8 / 50.4 | 3.2 / 2.7 | 1.9 / 2.2 |
| n10 | zip | 256m | 50.8 / 50.9 | 2.9 / 2.7 | 2.1 / 1.6 |
| n10 | zip | 512m | 50.6 / 51.1 | 3.0 / 2.9 | 1.9 / 2.6 |
| real zip | zip | 256m | 50.9 / 50.9 | 3.2 / 3.0 | 1.9 / 1.9 |
| real zip | zip | 512m | 51.4 / 51.1 | 3.0 / 2.4 | 2.7 / 1.9 |

Peak memory of the cgroup (memory.peak, MiB), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 233.6 / 229.1 | 171.4 / 172.2 | 163.3 / 161.1 |
| n1 | folder | 512m | 229.0 / 229.1 | 170.7 / 170.6 | 161.3 / 161.2 |
| n1 | zip | 256m | 228.9 / 229.0 | 165.6 / 165.6 | 161.2 / 161.2 |
| n1 | zip | 512m | 229.0 / 228.8 | 165.3 / 165.3 | 160.9 / 160.7 |
| n10 | folder | 256m | 256.0 / 256.0 | 256.0 / 256.0 | 256.0 / 256.0 |
| n10 | folder | 512m | 368.8 / 369.1 | 319.5 / 317.1 | 300.6 / 300.4 |
| n10 | zip | 256m | 256.0 / 256.0 | 256.0 / 256.0 | 256.0 / 256.0 |
| n10 | zip | 512m | 368.4 / 368.8 | 310.6 / 310.1 | 301.3 / 301.1 |
| real zip | zip | 256m | 256.0 / 256.0 | 256.0 / 256.0 | 256.0 / 256.0 |
| real zip | zip | 512m | 371.6 / 372.0 | 340.1 / 339.8 | 304.2 / 305.9 |

Peak RSS of the server process (VmHWM, MiB), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 234.5 / 234.7 | 159.9 / 160.7 | 150.6 / 148.5 |
| n1 | folder | 512m | 234.8 / 234.6 | 159.8 / 159.5 | 148.1 / 148.4 |
| n1 | zip | 256m | 234.2 / 234.8 | 154.3 / 154.4 | 148.3 / 148.2 |
| n1 | zip | 512m | 234.7 / 234.5 | 154.3 / 154.4 | 148.4 / 147.9 |
| n10 | folder | 256m | 237.6 / 238.2 | 167.7 / 166.2 | 150.7 / 151.1 |
| n10 | folder | 512m | 238.0 / 237.8 | 168.5 / 166.4 | 151.4 / 150.6 |
| n10 | zip | 256m | 237.6 / 237.7 | 157.2 / 157.2 | 151.0 / 151.3 |
| n10 | zip | 512m | 237.8 / 237.7 | 159.2 / 158.9 | 151.2 / 151.2 |
| real zip | zip | 256m | 237.8 / 237.7 | 187.3 / 187.2 | 151.2 / 151.3 |
| real zip | zip | 512m | 237.3 / 237.8 | 188.5 / 188.4 | 151.1 / 153.1 |

Wall time (s), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 3.1 / 2.19 | 2.08 / 1.76 | 2.0 / 1.77 |
| n1 | folder | 512m | 2.21 / 2.44 | 1.94 / 1.81 | 1.73 / 1.91 |
| n1 | zip | 256m | 2.23 / 2.27 | 2.02 / 2.01 | 2.04 / 1.97 |
| n1 | zip | 512m | 2.34 / 2.23 | 1.81 / 2.08 | 1.98 / 1.77 |
| n10 | folder | 256m | 21.65 / 19.2 | 18.53 / 17.1 | 16.53 / 16.73 |
| n10 | folder | 512m | 17.65 / 17.44 | 17.33 / 17.02 | 16.44 / 17.84 |
| n10 | zip | 256m | 18.23 / 17.78 | 18.34 / 17.85 | 19.16 / 16.69 |
| n10 | zip | 512m | 17.66 / 18.27 | 18.48 / 18.25 | 17.39 / 17.69 |
| real zip | zip | 256m | 18.88 / 19.39 | 19.16 / 17.48 | 17.14 / 17.33 |
| real zip | zip | 512m | 18.25 / 18.02 | 18.06 / 18.4 | 17.59 / 17.41 |

The static image has the lowest process peak in every row. The cause was
not measured.

What uses the memory in Rust (from an earlier run of this benchmark):
libjpeg-turbo keeps the DCT coefficients of the
whole image for a progressive JPEG, even when it decodes at 1/2 or 1/8 scale.
For the 34–40 Mpx photos of the benchmark (4:2:0), that is 100–120 MB. The
decoded pixels at 1/2 scale add 25–30 MB. The Rust process peak is this
decode plus about 25 MB. `jpeg-decoder` and `zune-jpeg` keep the same
coefficients (`zune-jpeg` has no scaled decode). To pass in 128m, a decoder
must keep only the coefficients that the scale uses (16 of 64 at 1/2 scale).
None of the three decoders measured here (`mozjpeg`, `jpeg-decoder`,
`zune-jpeg`) does this.

Time: in a local run of n1, the photos took 1.5 s of the 1.6 s of the
request, in libjpeg-turbo and libwebp (the C libraries that Pillow uses).

## Same requests to Python and to Rust

This comparison is from before the jobs.

23 requests went to the Python image and to each Rust image, with the same
fakes behind them: the limits, an unknown path, a method that is not
allowed, empty forms, invalid contributors, unsafe and unexpected files, the
caps on the files and on the body, a refused and an accepted contribution,
and the 31st request in one minute. 21 gave the same status and the same
JSON. The 2 others are in the list of differences: the URL-encoded form, and
the text for a `contributor` field that is not JSON.
