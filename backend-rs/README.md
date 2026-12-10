# backend-rs: the contribution API in Rust (experiment)

This folder holds an experiment. It is not deployed and nothing calls it.
It ports the backend (`backend/`, FastAPI) to Rust, to compare the Docker
image size, the memory and the time with the same requests.

## What is ported

The routes, the settings, the order of the checks, the status codes and the
JSON bodies are those of the Python backend with `enacit4r-contrib` 0.8.1
and `mmw-data` tools-0.4.1.

| Route | Answer |
| --- | --- |
| `GET /` | `{"name", "version"}` |
| `GET /healthz` | `{"status": "ok"}` |
| `GET /limits` | `{"max_files", "max_file_bytes", "max_total_bytes"}` |
| `POST /validate` | 200 `{"valid", "issues"}` |
| `POST /contributions` | 201 `{"valid", "issues", "id", "url"}` |

The settings come from the environment, with the names of
`modernmasonrydatabase/config.py` in upper case: `CONTRIBUTIONS_REPO`,
`CONTRIBUTIONS_BASE`, `DATASET_PATH`, `CONTRIBUTIONS_REVIEWERS`,
`CONTRIBUTIONS_MAX_OPEN`, `CONTRIBUTIONS_MAX_FILES`,
`CONTRIBUTIONS_MAX_FILE_BYTES`, `CONTRIBUTIONS_MAX_TOTAL_BYTES`,
`GITHUB_TOKEN`, `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY`,
`GITHUB_APP_INSTALLATION_ID`, `LFS_URL`, `LFS_TOKEN_URL`, `LFS_CLIENT_ID`,
`LFS_CLIENT_SECRET`. The defaults are the same.

Both POST routes take the request of the site's Submit page: multipart form
fields `name`, `email`, `institution` (`orcid` and `note` are optional), or
one JSON field `contributor`, and one `files` part per file, or one archive
part.

1. Limits. A body over the total cap plus 1 MiB gets 413. A client gets 429
   after 30 requests in 60 s on `/limits`, `/validate` and `/contributions`,
   and after 10 contributions in one hour. The client is the last
   `X-Forwarded-For` entry, else the peer address.
2. Intake (`src/upload.rs`). Each `files` part goes to a file in a temporary
   folder while it arrives. A `.zip`, `.tar.gz` or `.tgz` part is expanded one
   entry at a time, then removed. The rules are those of
   `enacit4r_contrib.bundle.read_upload`: unsafe paths, caps, junk files, top
   folder, duplicates, files outside the template.
3. Validator (`src/validate.rs`): a port of `mmw_data.validate`. The reference
   dataset and its References CSV come from the raw URL of the base branch.
   The service keeps them for 600 s. A failed refresh keeps the old copy.
   `/validate` answers 503 when it has no copy.
4. `/contributions` only. Without GitHub credentials it answers 503. An error
   issue gives 422 with the report. 25 open contributions (`contrib/`
   branches) give 429.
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
- The settings come from the environment only. Python also reads `.env`.
  `ROOT_PATH` has no effect.
- GitHub: each tree request goes when its batch is full. A failed connection
  is tried again (see `src/github.rs`).
- Git LFS: one request can take 600 s. Python stops at 60 s.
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
docker build -t eesd-import:full .
docker build -f Dockerfile.static -t eesd-import:static .
```

The tests call the routes over HTTP, against a fake GitHub, a fake LFS server
and a fake raw.githubusercontent.com (`src/api/tests.rs`).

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

## Results (2026-12-10, Docker Desktop on an Apple M-series, linux/arm64)

Three images: the Python backend (`backend/Dockerfile`, Alpine), this
service on distroless Debian 12 (`Dockerfile`, glibc) and this service as a
static binary on `scratch` (`Dockerfile.static`, musl).

| Image | `docker images` size | Content size | `docker save \| gzip` |
| --- | --- | --- | --- |
| Python | 234 MB | 45.6 MB | 45 267 780 bytes |
| Rust distroless | 66 MB | 13.9 MB | 13 665 797 bytes |
| Rust static | 18.7 MB | 5.14 MB | 5 125 634 bytes |

Each cell below is one `POST /contributions` on a new container, with the
default upload caps: run 1 / run 2. n1 and n10 hold 1 and 10 tests with
photos (15 MB and 146 MB). The real zip is one real submission
(135 MB). The three images talked to the same fakes over HTTP. The Python
image ran `bench/python_server.py`: the production app, with the GitHub
client and the dataset URL pointed at the fakes. Every run opened one pull
request on the fake GitHub and sent the same LFS objects: 12 objects
(16.5 MiB) for n1, 72 objects (60.7 MiB) for n10 and for the real zip.

The memory is read from outside the container. Idle is one second after
`/healthz` answers. memory.peak of the cgroup also counts the page cache of
the temporary files, which the kernel can free: at 256m it reaches the limit
for the three images, and no run was killed. VmHWM is the peak resident
memory of the server process alone.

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
| n1 | folder | 256m | 70.4 / 70.7 | 7.1 / 7.0 | 5.1 / 5.1 |
| n1 | folder | 512m | 70.5 / 70.3 | 7.0 / 7.0 | 5.1 / 5.1 |
| n1 | zip | 256m | 70.6 / 70.6 | 7.0 / 7.0 | 5.1 / 5.1 |
| n1 | zip | 512m | 70.3 / 70.4 | 7.0 / 7.0 | 5.1 / 5.1 |
| n10 | folder | 256m | 70.4 / 70.6 | 7.0 / 7.0 | 5.1 / 5.1 |
| n10 | folder | 512m | 70.6 / 70.3 | 7.1 / 7.0 | 5.1 / 5.1 |
| n10 | zip | 256m | 70.6 / 70.5 | 7.0 / 7.0 | 5.1 / 5.1 |
| n10 | zip | 512m | 70.3 / 70.5 | 7.0 / 7.0 | 5.1 / 5.1 |
| real zip | zip | 256m | 70.6 / 70.3 | 7.0 / 7.0 | 7.1 / 5.1 |
| real zip | zip | 512m | 70.3 / 70.4 | 7.0 / 7.0 | 5.1 / 5.1 |

Idle memory of the cgroup (memory.current, MiB), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 56.0 / 51.1 | 3.4 / 2.9 | 1.7 / 2.4 |
| n1 | folder | 512m | 50.8 / 50.9 | 3.2 / 2.9 | 1.9 / 1.7 |
| n1 | zip | 256m | 51.1 / 50.5 | 2.7 / 3.2 | 2.4 / 2.1 |
| n1 | zip | 512m | 50.6 / 50.9 | 3.0 / 2.4 | 2.7 / 2.4 |
| n10 | folder | 256m | 50.6 / 50.9 | 3.4 / 3.2 | 2.2 / 2.1 |
| n10 | folder | 512m | 50.8 / 50.4 | 2.9 / 2.7 | 2.1 / 1.9 |
| n10 | zip | 256m | 50.8 / 50.9 | 3.0 / 3.0 | 2.1 / 2.1 |
| n10 | zip | 512m | 50.6 / 51.1 | 2.7 / 3.2 | 2.4 / 2.4 |
| real zip | zip | 256m | 50.9 / 50.9 | 3.2 / 3.0 | 4.4 / 2.4 |
| real zip | zip | 512m | 51.4 / 51.1 | 3.2 / 2.7 | 2.0 / 2.4 |

Peak memory of the cgroup (memory.peak, MiB), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 233.6 / 229.1 | 169.0 / 170.5 | 161.0 / 160.9 |
| n1 | folder | 512m | 229.0 / 229.1 | 171.8 / 171.4 | 161.1 / 161.2 |
| n1 | zip | 256m | 228.9 / 229.0 | 165.1 / 166.1 | 161.4 / 161.0 |
| n1 | zip | 512m | 229.0 / 228.8 | 165.5 / 165.9 | 161.3 / 161.0 |
| n10 | folder | 256m | 256.0 / 256.0 | 256.0 / 256.0 | 256.0 / 256.0 |
| n10 | folder | 512m | 368.8 / 369.1 | 318.1 / 317.2 | 300.4 / 300.4 |
| n10 | zip | 256m | 256.0 / 256.0 | 256.0 / 256.0 | 256.0 / 256.0 |
| n10 | zip | 512m | 368.4 / 368.8 | 310.2 / 310.0 | 300.9 / 300.9 |
| real zip | zip | 256m | 256.0 / 256.0 | 256.0 / 256.0 | 256.0 / 256.0 |
| real zip | zip | 512m | 371.6 / 372.0 | 339.8 / 340.4 | 303.9 / 304.2 |

Peak RSS of the server process (VmHWM, MiB), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 234.5 / 234.7 | 158.0 / 159.2 | 148.4 / 148.2 |
| n1 | folder | 512m | 234.8 / 234.6 | 160.1 / 160.3 | 148.2 / 148.6 |
| n1 | zip | 256m | 234.2 / 234.8 | 153.7 / 154.4 | 148.2 / 148.3 |
| n1 | zip | 512m | 234.7 / 234.5 | 154.2 / 154.4 | 148.2 / 148.3 |
| n10 | folder | 256m | 237.6 / 238.2 | 165.6 / 165.0 | 150.8 / 151.1 |
| n10 | folder | 512m | 238.0 / 237.8 | 166.6 / 166.2 | 150.8 / 150.8 |
| n10 | zip | 256m | 237.6 / 237.7 | 157.2 / 157.3 | 151.0 / 151.0 |
| n10 | zip | 512m | 237.8 / 237.7 | 159.1 / 158.8 | 151.3 / 151.1 |
| real zip | zip | 256m | 237.8 / 237.7 | 186.6 / 186.8 | 153.0 / 151.3 |
| real zip | zip | 512m | 237.3 / 237.8 | 188.0 / 188.5 | 151.2 / 151.1 |

Wall time (s), run 1 / run 2:

| Upload | Form | Limit | Python | Rust distroless | Rust static |
| --- | --- | --- | --- | --- | --- |
| n1 | folder | 256m | 3.1 / 2.19 | 1.91 / 1.93 | 1.79 / 1.72 |
| n1 | folder | 512m | 2.21 / 2.44 | 1.94 / 1.7 | 1.88 / 1.88 |
| n1 | zip | 256m | 2.23 / 2.27 | 1.97 / 1.97 | 1.92 / 1.87 |
| n1 | zip | 512m | 2.34 / 2.23 | 1.88 / 1.92 | 1.91 / 1.94 |
| n10 | folder | 256m | 21.65 / 19.2 | 16.56 / 17.04 | 16.15 / 16.58 |
| n10 | folder | 512m | 17.65 / 17.44 | 17.98 / 17.39 | 17.66 / 16.54 |
| n10 | zip | 256m | 18.23 / 17.78 | 17.08 / 16.71 | 16.52 / 16.61 |
| n10 | zip | 512m | 17.66 / 18.27 | 17.33 / 19.26 | 18.96 / 16.94 |
| real zip | zip | 256m | 18.88 / 19.39 | 17.11 / 19.95 | 17.2 / 17.34 |
| real zip | zip | 512m | 18.25 / 18.02 | 17.34 / 17.21 | 17.39 / 16.7 |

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

Time: the photos take most of the time, in libjpeg-turbo and libwebp (the
same C libraries as Pillow). Rust is not faster there.
