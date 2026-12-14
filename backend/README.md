# Backend: the contribution API

This folder holds the backend of the site: a Rust service (crate
`eesd-import`). Only the Submit page calls it. It checks a contribution and
sends it to the data repository as a pull request.

Until 2026-12-11 the backend was a Python service (FastAPI, with the library
`enacit4r-contrib` and the validator `mmw-data`). The project measured the two
on the dev cluster and kept the Rust one: see [Measurements](#measurements).
The Python service is on the branch `python-backend`. Its
[SWITCH_TO_RUST.md](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/blob/python-backend/SWITCH_TO_RUST.md)
tells why the project changed and how to go back.

## Routes

The routes are at `/`. The ingress removes `/api` before a request reaches
the service.

| Route | Answer |
| --- | --- |
| `GET /` | `{"name", "version"}`: the name and the version of the crate |
| `GET /healthz` | `{"status": "ok"}` |
| `GET /limits` | `{"max_files", "max_file_bytes", "max_total_bytes"}` |
| `POST /validate` | 200 `{"valid", "issues"}`, with `"upload"` for a valid upload |
| `POST /contributions` | 202 `{"job", "state": "queued"}` |
| `GET /contributions/jobs/{job}` | 200 `{"job", "state"}`, then with `"status"` and `"result"` |

### Settings

The settings come from the environment only. The
[README of the repository](../README.md#contributions-configuration) gives the
meaning and the default of each one. The service reads a name in any case:
`GITHUB_TOKEN` and `github_token` are the same setting. An empty value is the
same as no value.

| Setting | Default |
| --- | --- |
| `CONTRIBUTIONS_REPO`, `CONTRIBUTIONS_BASE`, `DATASET_PATH`, `CONTRIBUTIONS_REVIEWERS`, `CONTRIBUTIONS_MAX_OPEN` | See the README of the repository |
| `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY`, `GITHUB_APP_INSTALLATION_ID`, `GITHUB_TOKEN` | None |
| `LFS_URL`, `LFS_TOKEN_URL`, `LFS_CLIENT_ID`, `LFS_CLIENT_SECRET` | See the README of the repository |
| `CONTRIBUTIONS_MAX_FILES` | 5000 files in one upload |
| `CONTRIBUTIONS_MAX_FILE_BYTES` | 1 GiB for one file, or for one archive before extraction |
| `CONTRIBUTIONS_MAX_TOTAL_BYTES` | 2 GiB for all files, after extraction |
| `GITHUB_API_URL` | `https://api.github.com`. The tests and the benchmark change it. |
| `GITHUB_RAW_URL` | `https://raw.githubusercontent.com`. The tests and the benchmark change it. |
| `WEB_DECODE` | Not set. `once` decodes each photo once for both web versions. |

- `GITHUB_APP_PRIVATE_KEY` is the PEM text, with line ends or with the two
  characters `\n` in their place.
- `CONTRIBUTIONS_REVIEWERS` is a list of GitHub logins with commas between
  them.
- The three `GITHUB_APP_*` settings go together. With only one or two of
  them, the service stops at the start with a message.
- `GITHUB_APP_INSTALLATION_ID` and the `CONTRIBUTIONS_MAX_*` settings must be
  numbers, or the service stops at the start.
- The temporary folders go to `TMPDIR`, else to `/tmp`.

### A request

Both POST routes take the request of the site's Submit page: multipart form
fields `name`, `email`, `institution` (`orcid` and `note` are optional), or
one JSON field `contributor`, and one `files` part per file, or one archive
part. `/contributions` also takes a field `upload` in place of the `files`
parts. See [Kept uploads](#kept-uploads).

1. Limits. A body over the total cap plus 1 MiB gets 413. A client gets 429
   after 30 requests in 60 s on `/limits`, `/validate` and
   `POST /contributions`, and after 10 contributions in one hour. The polls
   of a job do not count. The client is the last `X-Forwarded-For` entry,
   else the peer address. The upload caps are in [Settings](#settings).
   More caps are constants of the code: a CSV is 16 MiB and 1 000 000
   cells at most, a file keeps 1000 issues and a check 10 000, a photo is
   50 megapixels at most, the decoded pixels of a photo are 80 MB at most,
   and a Git LFS pointer is 1024 bytes at most (see steps 3 and 5). The
   service runs 2 checks of the validator at a time, or 1 photo conversion.
2. Intake (`src/upload.rs`). Each `files` part goes to a file in a temporary
   folder while it arrives. A `.zip`, `.tar.gz` or `.tgz` part is expanded one
   entry at a time, then removed. The rules are those of
   `enacit4r_contrib.bundle.read_upload`: unsafe paths, caps, junk files, top
   folder, duplicates, files outside the template.
3. Validator (`src/validate.rs`): a port of `mmw_data.validate`
   (tools-0.4.1), the Python validator of the data repository. See
   [The two validators](#the-two-validators). The reference dataset and its
   References CSV come from the raw URL of the base branch. The service
   keeps them for 600 s. A failed refresh keeps the old copy. `/validate`
   answers 503 when it has no copy. The validator has these caps of its
   own, because the upload caps let a file of 1 GiB in:
   - A CSV of the submission (the Database CSV, the References CSV, each
     curve) is 16 MiB at most. The largest CSV of the dataset is 227 KB. The
     validator reads the size before the content. It does not read a larger
     CSV, and gives the error issue `CSV too large: N MiB (max 16 MiB)` on
     that file. The checks that need the content of that file do not run.
   - A CSV of the submission has 1 000 000 cells at most. A row without a
     cell counts as one cell. The largest CSV of the dataset has 27 020
     cells. The bytes alone do not limit the memory: 16 MiB of `1,2` lines
     took 672 MiB in the reader, and takes 101 MiB with this cap. The reader
     stops at the cap and gives the error issue
     `CSV too large: more than 1000000 cells`. The checks of that file do
     not run. For the Database CSV (76 columns), that is 13 153 specimen
     rows.
   - A photo is 50 megapixels at most (width x height). The largest photo of
     the dataset is 8177 x 4921 (40.2 megapixels). The validator reads the
     size from the header only: the IHDR chunk of a PNG, the SOF segment of a
     JPEG. A larger photo gives the error issue
     `photo too large: W x H pixels (max 50 megapixels)`. A JPEG or PNG
     without such a header gives `not a JPG image` or `not a PNG image`. A
     Git LFS pointer has no header and no pixel check. A photo is also 20 MB
     at most (`photo larger than 20 MB`).
   - The decoded pixels of a photo are 80 MB at most (`MAX_DECODED_BYTES`).
     The pixel cap alone does not bound the memory: see
     [Memory of the caps](#memory-of-the-caps).
     - PNG: width x height x channels x bytes per sample, from the IHDR
       chunk. A tRNS chunk before the pixels adds an alpha channel, and a
       palette counts as RGB. That is 26.6 megapixels of RGB at 8 bits, 20
       of RGBA at 8 bits, 13.3 of RGB at 16 bits and 10 of RGBA at 16 bits.
       A larger PNG gives the error issue
       `PNG too large: M megapixels at B bytes per pixel (max 80 MB of pixels): send a JPEG or a smaller PNG`.
       The dataset has no PNG photo.
     - JPEG: 3 bytes a pixel, at the scale of the decode for the 1920 px
       version. That scale is 1/8, 1/4 or 1/2 when both sides stay at 1920
       px or more, else the full scale. A photo with a side under 3840 px
       is decoded at full scale, so it is 26.6 megapixels at most. The
       largest photo of the dataset, 8177 x 4921, is decoded at 1/2 scale
       to 30.2 MB. A JPEG over the cap gives the error issue
       `photo too large for its shape: W x H pixels is decoded at full scale to N MB of pixels (max 80 MB): send a smaller photo`.
   - A file keeps its first 1000 issues (`MAX_ISSUES_PER_FILE`). It then gets
     one more error issue,
     `more than 1000 issues in this file: the others are not shown`, and the
     next ones are not kept. The check of a curve stops there. A check keeps
     10 000 issues for all the files (`MAX_ISSUES`). It then gets one more
     error issue without a file,
     `more than 10000 issues in this submission: the others are not shown`,
     and does not read the next curves.
   - A Git LFS pointer is 1024 bytes at most (a real one is under 200 bytes).
     The validator reads a pointer whole. It does not read a longer file that
     starts with the first line of a pointer: that file is a photo like any
     other, and gives `not a JPG image` or `not a PNG image`.
4. `/contributions` only. Without GitHub credentials it answers 503. An
   invalid contributor gives 422, a refused upload gives 400, and an error
   issue of the intake gives 422 with the report. With a field `upload`, the
   files are those of the ticket, and a ticket that the service does not
   know gives 409. An upload that passes the
   intake becomes a job, and the answer is 202 with the id of the job. The
   job does the validator again and the next steps. See [Jobs](#jobs).
5. Photos (`src/photos.rs`), only with the LFS client credentials. Without
   them the upload skips the photos with a warning. Each photo
   (`07_fig_setup/` to `10_fig_cracks/`, JPEG or PNG) gets two WebP web
   versions, 512 px and 1920 px wide, quality 85. The service does one photo
   at a time. The decode has the same caps as the validator, from the same
   constants (`MAX_PHOTO_PIXELS` and `MAX_DECODED_BYTES`) and with the same
   messages: it reads the header, and refuses a larger photo before it
   allocates the pixels.
6. Git LFS (`src/lfs.rs`). The patterns come from `.gitattributes` on the
   base branch. Each tracked file is hashed and sent with the batch API: a
   new token for each batch of 20 objects, 4 uploads at a time. A photo that
   no pattern tracks stops the submission.
7. GitHub (`src/github.rs`): the branch `contrib/<id>`, one commit with the
   CSVs, the README and the LFS pointers, the pull request, the reviewers. A
   failure gives 502 and removes the branch.

The CPU work (archives, validator, photos, hashes) runs on blocking threads.

The heavy work shares one budget of 2 permits (`HEAVY_PERMITS`), for the
memory of the pod. A check of the validator takes 1 permit, for `/validate`
and for a job. The photo conversion of a job takes the 2 permits. So the
service runs two checks at the same time, or one photo conversion alone,
and never a photo conversion beside a check. Work without a permit is not
refused: it waits, with its files on disk. A job gives back the permit of
its check before it asks for the permits of its photos. The wait has no
time limit of its own. The intake of the uploads, the hashes and the
requests to Git LFS and GitHub take no permit.

### Jobs

A contribution always runs as a job. A proxy can cut a long request, and a
submission with photos can take more than one minute.

- `POST /contributions` answers `202 {"job": "<id>", "state": "queued"}`.
  The id is 16 bytes from the random source of the system, in URL-safe
  base64.
- `GET /contributions/jobs/{job}` answers 200 with `{"job", "state"}`. The
  state is `queued`, then `running`, then `done`. A job that is done also
  has `status` and `result`: the status code and the body of the answer to
  the contribution. That is 201 with `id` and `url`, 422 with the report,
  429 when 25 contributions (`contrib/` branches) wait for review, or 502
  after a failure.
- A job that is unknown or that ended more than 3600 s ago gives
  `404 {"detail": "No such job"}`.
- One job runs at a time, and 5 more can wait. Over that,
  `POST /contributions` answers
  `429 {"detail": "Too many submissions wait on the server. Try again later."}`,
  removes the files, and does not count the attempt of the client.
- The job owns the temporary folder of the upload, and removes it when it
  ends, also after a failure or a panic. A job that panics is done with 502.
- The jobs are in the memory of the process. A restart loses the jobs that
  run or wait, and their polls then get 404. With several replicas, the
  gateway must keep each browser on one pod (cookie affinity).

### Kept uploads

The Submit page sends the files once. `/validate` keeps them, and
`/contributions` uses them again.

- `POST /validate` keeps the folder of an upload that passes the intake and
  has no error issue. The answer is then
  `{"valid": true, "issues": [...], "upload": "<ticket>"}`. The ticket is 16
  bytes from the random source of the system, in URL-safe base64. For any
  other upload, the service removes the folder and the answer has no
  `upload` key.
- `POST /contributions` takes the form field `upload=<ticket>` in place of
  the `files` parts. The job runs on the kept files. The checks, the job and
  the answers are those of a request that holds the same files.
- A ticket works once. A ticket that is unknown, used or too old gives
  `409 {"detail": "The checked files are no longer on the server. Send them again."}`.
  That request does not count as a contribution of the client. The Submit
  page then sends the files.
- A request with `upload` and `files` gives
  `400 {"detail": "Send 'upload' or 'files', not both"}`.
- The service uses the ticket after the checks of the contributor. A 422 on
  the contributor, the 400 above and the 429 of a client over 10
  contributions in one hour keep the files. After that point each refusal
  removes them, also the 429 of a full waiting list.
- The service keeps an upload for 1800 s, and keeps 2 uploads at most. A
  third one removes the oldest. The `/tmp` of the pod is limited.
- The service removes the folder when the upload is too old, when another
  one takes its place, and when the job ends, also after a failure or a
  panic.
- The kept uploads are in the memory of the process. After a restart, or on
  another replica, the ticket is unknown: the answer is 409.

## The two validators

`src/validate.rs` is a port of the Python module `mmw_data.validate`
(package `mmw-data`, in the `tools/` folder of the data repository). The data
repository keeps the Python module for its CI and its ingest. When a rule
changes there, change it here too.

`bench/diff_validate.py` runs the two validators on the same folders and
compares their issues (see its docstring). It installs nothing: put
`mmw-data` from the data repository in the Python environment first. Before
the switch, 59 of 59 folders gave the same issues.

```bash
pip install "mmw-data @ git+https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-data@tools-0.4.1#subdirectory=tools"
cargo build --release
python -I bench/diff_validate.py --rust target/release/eesd-import \
  --dataset DATASET.csv --references REFERENCES.csv FOLDER...
```

## Differences from the former Python service

The routes, the settings, the order of the checks, the status codes and the
JSON bodies are those of the Python service, which used `enacit4r-contrib`
(`contribution_router` with `background=True`) and `mmw-data`. These points
differ.

- `GET /` answers the name and version of this crate (`eesd-import`), not
  those of the Python package. release-please sets the version in
  `Cargo.toml` and `Cargo.lock`.
- The keys of a JSON object come in alphabetical order.
- A part over a cap is read and dropped, and the request is read to its end
  before the 400. Python wrote the whole request to disk first.
- A body over the body limit is read and dropped, up to twice the limit,
  before the 413. Python answered at once.
- A body that is not multipart is an empty form. Python also read a
  URL-encoded form. The text of a 400 for a malformed multipart body is that
  of axum.
- The text of "Unsafe path" has Python's `repr` of the name, but a character
  over U+007F that does not print is not escaped.
- The 422 of an invalid contributor has the error list of pydantic (`type`,
  `loc`, `msg`, `input`, `ctx`). Two cases differ: an ORCID takes ASCII
  digits only (pydantic takes any Unicode digit), and the text for a
  `contributor` field that is not JSON is that of `serde_json`.
- The id of a contribution has the UTC date. Python had the local date.
- The service drops the idle clients of the contribution limit when it knows
  more than 10 000. Python kept them all.
- The request limit does not count `GET /contributions/jobs/{job}`.
- The settings come from the environment only. Python also read `.env`.
  `ROOT_PATH` has no effect. With an incomplete set of `GITHUB_APP_*`
  settings, the service stops at the start. Python started, and answered 503
  on `/contributions` when there was no token.
- GitHub: each tree request goes when its batch is full. A failed connection
  is tried again (see `src/github.rs`).
- Git LFS: one request can take 600 s. Python stopped at 60 s. The two
  clients speak HTTP/1.1 only. The Python client (httpx2) had `http2=False`
  by default. Here, the client of `reqwest` has `http1_only()`, because it
  takes HTTP/2 by default when the server has it.
- CMYK JPEG photos: refused (Pillow converted them).
- A palette PNG with transparency gives an RGBA WebP here. Python gave RGB.
- A photo over 50 megapixels is refused by the validator and by the decode.
  Pillow refused a photo over about 179 megapixels at the decode, and
  `mmw_data.validate` has no pixel check.
- The validator does not read a CSV over 16 MiB, and stops at 1 000 000
  cells. `mmw_data.validate` has no such cap.
- The validator refuses a JPEG or PNG photo that has the first bytes of its
  type but no header with a size. `mmw_data.validate` checks the first bytes
  only.
- A photo whose decoded pixels are over 80 MB is refused by the validator
  and by the decode: a PNG at its full size, a JPEG at the scale of the
  decode. Pillow and `mmw_data.validate` have no such cap.
- A file keeps 1000 issues, and a check 10 000, each with one more issue
  that tells so. `mmw_data.validate` gives every issue. The two validators
  differ only for a file with more than 1000 issues or a submission with
  more than 10 000.
- The service runs 2 checks of the validator at the same time, or 1 photo
  conversion, and the next ones wait.
- A file over 1024 bytes that starts with the first line of a Git LFS
  pointer is not a pointer. `mmw_data.validate` reads it whole and takes it
  as a pointer.
- Two more settings, for the tests and the benchmark: `GITHUB_API_URL` and
  `GITHUB_RAW_URL`. One more for the photos: `WEB_DECODE`.

These parts of the Python service have no equivalent here.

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

You need Rust (stable), `cmake` and `nasm`: `mozjpeg` and `aws-lc` compile C
and assembly code.

```bash
make dev             # the service on port 8000 ($BACKEND_PORT)
make test            # cargo test
make lint            # rustfmt (check) and clippy
cargo build --release
GITHUB_TOKEN=... LFS_CLIENT_ID=... LFS_CLIENT_SECRET=... target/release/eesd-import 8000
target/release/eesd-import validate FOLDER DATASET.csv [REFERENCES.csv]
target/release/eesd-import web PHOTO.jpg 1920 out.webp   # one web version
docker build -t backend .
```

The tests call the routes over HTTP, against a fake GitHub, a fake LFS server
and a fake raw.githubusercontent.com (`src/api/tests.rs`). No request leaves
the machine. `tests/data/` holds the files that the tests read: the Database
CSV in full (one test sends each of its rows to the validator), 6 rows of
the References CSV, and the curves of one specimen, with 20 rows of its
force-displacement curve.

`bench/run.py` posts uploads to a server and measures it (see its docstring).
It serves the same fakes, so no request leaves the machine. It needs Python
with `httpx`. It serves `tests/data/` as the reference dataset, unless
`--reference` names another folder. DATASETS is the output of
`backend/bench/make_datasets.py` on the branch `bench/upload-memory`.

```bash
python bench/run.py DATASETS --n 1,10          # the local binary
python bench/run.py DATASETS --n 1,10 --zip SUBMISSION.zip --routes contributions \
  --repeat 2 --docker backend
```

## Deployment

[`deploy.yml`](../.github/workflows/deploy.yml) builds the `Dockerfile` of
this folder and names the image `backend`, after the folder. It refuses an
image that has HIGH or CRITICAL findings with a fix (Trivy).

- The image listens on port 8000 and answers `GET /healthz`.
- The image is a static binary (musl) on Chainguard's static base
  (`cgr.dev/chainguard/static`). The base has the CA certificates, the user
  `nonroot` and a package database, and no libc and no shell. Trivy reads
  the package database, so the gate scans a real package list.
- The image runs as user 65532 and starts with its `CMD` only. It writes
  only under `/tmp`. Mount a disk-backed volume there, sized for the upload
  limits.
- The pod gets its settings from one secret (see [Settings](#settings)).
- The jobs, the kept uploads and the limits are in the memory of the
  process. The deployment runs 2 replicas, and a cookie of the gateway keeps
  each browser on one pod. Each pod counts its limits alone.

These points were checked on 2026-12-11.

- The image answered `/healthz` and a `POST /validate` with
  `docker run --read-only --tmpfs /tmp`. The validator read the public
  dataset over HTTPS, with the CA certificates of the base.
- `trivy image --severity HIGH,CRITICAL --ignore-unfixed` (0.76.2) gave exit
  code 0. It detected the system `wolfi`, 2 packages (`ca-certificates-bundle`,
  `wolfi-baselayout`) and no finding.
- The linux/amd64 build passed under emulation on arm64 (231 s, no cache).

## Measurements

### Dev cluster (2026-12-11)

The same submission went to the two backends on the dev cluster: a zip of
135 MB with 10 tests and 40 photos.

| Measure | Python | Rust |
| --- | --- | --- |
| Idle memory of the server process | 71 MiB | 6 MiB |
| Peak memory of the server process | 240 MiB | 154 MiB |
| Peak of the pod counter | 368 MiB | 301 MiB |
| Time of the submission job | about 45 s | about 30 s |
| Image, compressed | 45.6 MB | 5.2 MB |

The Rust image of that day was the same binary on `scratch`. The image of
this folder adds Chainguard's static base to that binary: 5 225 735 bytes
for `docker save | gzip`, against 5 147 846 bytes on `scratch`.

### Memory of the caps (2026-12-14)

Peak memory of the release binary on macOS arm64 (`/usr/bin/time -l`,
maximum resident set size), for files at the caps. These numbers are not
from the musl image and not from a pod.

`eesd-import validate` on a submission with one CSV of 16 MiB:

| Content of the CSV | No cell cap | With the cell cap |
| --- | --- | --- |
| `1,2` lines | 672 MiB | 101 MiB |
| Commas only | 412 MiB | 51 MiB |
| Line ends only | 412 MiB | 51 MiB |
| A normal submission, for comparison | 11 MiB | 11 MiB |

The same command on CSVs that pass the two caps, without and with the caps
on the issues. The peak counts the JSON that the command prints:

| Submission | Issues, no cap | Peak, no cap | Issues, with the caps | Peak, with the caps |
| --- | --- | --- | --- | --- |
| A curve of 499 990 lines `1,2` (2.0 MiB) | 0 on the curve | 93 MiB | 0 on the curve | 93 MiB |
| A curve of 499 990 lines `1,x` (2.0 MiB) | 499 990 | 267 MiB | 1001 | 93 MiB |
| A curve of 493 447 lines `1,` and 30 letters (16 MiB) | 493 447 | 304 MiB | 1001 | 112 MiB |
| 4999 curves of 1001 lines `1,x` (20 MB in all) | 5 004 001 | 1864 MiB | 10 001 | 19 MiB |

The caps count the issues, not their bytes. An issue of a curve holds its
row, and a cell can hold 131 072 characters. With curves of 16 MiB that hold
128 rows of `1,` and 131 000 letters, each curve adds 128 issues and about
27 MiB to the peak: 204 MiB for 5 curves, 381 MiB for 10 and 650 MiB for
20. The upload cap of 2 GiB is the only limit of this case.

`eesd-import web PHOTO 1920 OUT` on a PNG of 50 megapixels (10000 x 5000),
with the pixel cap only. Each file is under 1 MB:

| PNG | Peak |
| --- | --- |
| RGB, 8 bits | 195 MiB |
| RGBA, 8 bits | 460 MiB |
| RGB, 16 bits | 481 MiB |
| RGBA, 16 bits | 649 MiB |

The same command on the largest PNG that passes the cap of 80 MB, for three
shapes: 10000 px wide, 2288 px wide, and 1920 px wide (not resized). The
last column is the highest peak of the three shapes, and of the width 512.

| PNG | 10000 px wide | 2288 px wide | 1920 px wide | Highest |
| --- | --- | --- | --- | --- |
| RGB, 8 bits (26.6 megapixels) | 107 MiB | 234 MiB | 231 MiB | 234 MiB |
| RGBA, 8 bits (20 megapixels) | 190 MiB | 356 MiB | 354 MiB | 356 MiB |
| RGB, 16 bits (13.3 megapixels) | 135 MiB | 198 MiB | 145 MiB | 198 MiB |
| RGBA, 16 bits (10 megapixels) | 137 MiB | 224 MiB | 220 MiB | 262 MiB |

The highest peak of RGBA at 16 bits is for 610 x 16383. A photo that is
1920 px wide or less is not resized, and the WebP encode then holds the
whole image. With a cap of 150 MB, an RGBA PNG of 2288 x 16383 at 8 bits
took 658 MiB.

The same command on a progressive JPEG, with the pixel cap only. A JPEG
with a side under 3840 px is decoded at full scale for the 1920 px version:

| JPEG | 1920 px | 512 px |
| --- | --- | --- |
| 1920 x 16383, 4:2:0 (31.5 megapixels) | 319 MiB | 132 MiB |
| 1920 x 16383, 4:4:4 (31.5 megapixels) | 409 MiB | 234 MiB |
| 3051 x 16383, 4:2:0 (50 megapixels) | 421 MiB | 173 MiB |
| 3051 x 16383, 4:4:4 (50 megapixels) | 473 MiB | 317 MiB |

The cap of 80 MB refuses these four. The largest JPEG that passes the two
caps, for the 1920 px version (the 512 px version takes less in each row):

| JPEG | Decode | 4:2:0 | 4:4:4 |
| --- | --- | --- | --- |
| 10000 x 5000 (50 megapixels) | 1/2 scale, 37.5 MB | 203 MiB | 353 MiB |
| 13020 x 3840 (50 megapixels) | 1/2 scale, 37.5 MB | 207 MiB | 350 MiB |
| 7071 x 7071 (50 megapixels) | 1/2 scale, 37.5 MB | not measured | 367 MiB |
| 3840 x 13020 (50 megapixels, 1920 px wide after the decode) | 1/2 scale, 37.5 MB | 239 MiB | 399.7 MiB |
| 13888 x 1920 (26.7 megapixels) | full scale, 80 MB | 165 MiB | 252 MiB |
| 3839 x 6946 (26.7 megapixels) | full scale, 80 MB | 208 MiB | 294 MiB |
| 2288 x 11654 (26.7 megapixels) | full scale, 80 MB | 285 MiB | 363 MiB |
| 1920 x 13888 (26.7 megapixels, not resized) | full scale, 80 MB | 271 MiB | 348 MiB |

The same JPEG of 50 megapixels at 4:4:4 with an EXIF orientation of 6 (a
rotation of 90 degrees, which makes one more copy of the pixels):

| JPEG | 1920 px | 512 px |
| --- | --- | --- |
| 13020 x 3840 | 417.8 MiB | 320.0 MiB |
| 7680 x 6510 | 403.2 MiB | 301.7 MiB |
| 3840 x 13020 | 386.0 MiB | 314.4 MiB |

Two cases remain that the caps do not bound under 400 MiB.

- A check with long values in its issues (see above): 650 MiB for 20 curves
  of 16 MiB, and more with more curves. Two such checks can run at the same
  time.
- The photo conversion of a progressive 4:4:4 JPEG of 50 megapixels: 417.8
  MiB with a rotation, 399.7 MiB without (3840 x 13020). The decoder holds
  the DCT coefficients of the whole image (300 MB for 50 megapixels at
  4:4:4), at any scale. Only the pixel cap bounds them: the photo is decoded
  at 1/2 scale to 37.5 MB, so a lower cap than 80 MB does not change it. A
  photo conversion runs alone (see `HEAVY_PERMITS`), so no check adds to
  this number.

### Local benchmark (2026-12-10, Docker Desktop on an Apple M-series, linux/arm64)

These results are from before the jobs: each `POST /contributions` answered
201 in the request. `bench/run.py` now waits for the job, with one poll each
0.2 s.

Three images: the Python backend (Alpine), this service on distroless
Debian 12 (glibc) and this service as a static binary on `scratch` (musl).
The project kept the static binary. The distroless image is not in this
repository: on 2026-12-11 its base had 2 HIGH findings with a fix (libc6,
libssl3), which fail the Trivy gate.

| Image | `docker images` size | Content size | `docker save \| gzip` |
| --- | --- | --- | --- |
| Python | 234 MB | 45.6 MB | 45 267 780 bytes |
| Rust distroless | 66 MB | 13.9 MB | 13 688 973 bytes |
| Rust static | 18.8 MB | 5.17 MB | 5 147 846 bytes |
| The image of this folder (2026-12-11, linux/arm64) | 19.3 MB | 5.25 MB | 5 225 735 bytes |

Each cell below is one `POST /contributions` on a new container, with the
default upload caps: run 1 / run 2. n1 and n10 hold 1 and 10 tests with
photos (15 MB and 146 MB). The real zip is one real submission
(135 MB). The three images talked to the same fakes over HTTP. The Python
image ran the production app, with the GitHub client and the dataset URL
pointed at the fakes. Every run opened one pull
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

### Same requests to Python and to Rust

This comparison is from before the jobs.

23 requests went to the Python image and to each Rust image, with the same
fakes behind them: the limits, an unknown path, a method that is not
allowed, empty forms, invalid contributors, unsafe and unexpected files, the
caps on the files and on the body, a refused and an accepted contribution,
and the 31st request in one minute. 21 gave the same status and the same
JSON. The 2 others are in the list of differences: the URL-encoded form, and
the text for a `contributor` field that is not JSON.
