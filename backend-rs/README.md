# backend-rs: the contribution import in Rust (experiment)

This folder holds an experiment. It is not deployed and nothing calls it.
It ports the import path of the contribution API to Rust. The goal is to
compare memory, time and temporary disk with the Python backend (`backend/`,
branch `feat/streaming-import`), with the same benchmark.

## What it does

`POST /contributions` takes the same request as the site's Submit page:
multipart form fields `name`, `email`, `institution` (`orcid` and `note` are
optional) and one `files` part per file, or one archive part.

1. Each `files` part goes to a file in a temporary folder while it arrives.
   The caps apply while the bytes arrive: 500 parts, 1 GiB a part, 2 GiB in
   total (`BENCH_LIMITS=lifted` raises them to 100 000 and 4 GiB).
2. A `.zip`, `.tar.gz` or `.tgz` part is expanded one entry at a time, then
   removed. The rules are those of `enacit4r_contrib.bundle.read_upload`.
   An unsafe path refuses the upload. The service skips `__MACOSX/`,
   `.DS_Store` and symbolic links. It reads each entry with a one-byte margin
   over the caps. It removes a top folder that all files share. Duplicates and
   files outside the template are errors.
3. Each photo (`07_fig_setup/` to `10_fig_cracks/`, JPEG or PNG) gets two WebP
   web versions, 512 px and 1920 px wide, quality 85. The rules are those of
   `PhotoSink`. The EXIF orientation applies. A photo is never enlarged. PNG
   transparency stays. A JPEG decodes at the smallest scale (1/8, 1/4, 1/2)
   whose two sides stay at least the target width. The service does one photo
   at a time. A photo that no LFS pattern tracks stops the submission.
4. Each file that `.gitattributes` tracks is hashed (SHA256, 1 MiB chunks) and
   sent to the Git LFS server with the batch API: a new token for each batch
   of 20 objects, 4 uploads at a time, `Content-Length` on each streamed PUT,
   then verify. The credentials go only to the LFS host.
5. Stand-in for the commit: the CSVs, the README and the pointer files go to
   `COMMIT_DIR/contrib/<id>/submissions/<id>/`.

`POST /validate` runs steps 1 and 2 and answers the intake issues.

## What it does not do

- The CSV validator (`mmw_data.validate`): not ported. `/validate` and
  `/contributions` only run the intake checks. In the Python benchmark, the
  validator takes 0.5 s of 15 s at n10. It is not the memory peak.
- GitHub: no branch, commit or pull request. The `.gitattributes` patterns come
  from the file `gitattributes` (the test fixture), or the file that
  `GITATTRIBUTES` names, not from the base branch.
- The rate limits, the queue limit (`max_open`), the `contributor` JSON field
  and the signed-in identity.
- CMYK JPEG photos: refused (Pillow converts them).
- A palette PNG with transparency gives an RGBA WebP here. Python gives RGB.
- No guard on the pixel count of a photo (Pillow refuses decompression bombs).
- The photo checks of the validator (file signature, 20 MiB a photo).

## Crates

| Step | Crate | Why |
| --- | --- | --- |
| HTTP, multipart | `axum` (multer) | Streams each part. Has a body limit. |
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
LFS_URL=... LFS_TOKEN_URL=... LFS_CLIENT_ID=... LFS_CLIENT_SECRET=... \
  target/release/eesd-import 8000
target/release/eesd-import web PHOTO.jpg 1920 out.webp   # one web version
docker build -t eesd-import:rust .
```

`bench/run.py` is a copy of `backend/bench/run.py` with `--backend`,
`--docker-cmd` and two more columns (see its docstring). With the Python
backend's virtual environment:

```bash
python bench/run.py DATASETS --limits lifted \
  --server-cmd "$PWD/target/release/eesd-import {port}" --server-name rust
python bench/run.py DATASETS --n 1,10 --routes contributions --limits lifted \
  --docker eesd-import:rust --docker-cmd "eesd-import 8000" --memory 128m,256m
```

## Results (2026-12-10, Apple M-series, `BENCH_LIMITS=lifted`)

Same datasets, same runner, same fake LFS server. Each line is one run of
`POST /contributions`. Both servers sent the same LFS objects (12, 72, 112,
232, 352) and the same bytes. Another benchmark ran on the machine at the same
time, so the times are approximate. The Rust and Python lines ran one after
the other.

In Docker (Linux, the production target). "Process peak" is VmHWM of the
server process. memory.peak of the cgroup also counts the page cache of the
temporary files.

| n | Form | Python process peak | Rust process peak | Python time | Rust time | Smallest limit that passes |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | folder | 226 MiB | 157 MiB | 2.1 s | 2.0 s | Python 256m, Rust 192m |
| 1 | zip | 225 MiB | 153 MiB | 2.0 s | 2.1 s | Python 256m, Rust 192m |
| 10 | folder | 230 MiB | 164–174 MiB | 19.2–20.7 s | 17.4–17.8 s | Python 256m, Rust 192m |
| 10 | zip | 229 MiB | 155–157 MiB | 19.6–19.8 s | 17.6–19.1 s | Python 256m, Rust 192m |

The limits tried are 128m, 192m, 256m and 512m, one run each. Both fail at
128m. At 192m, Rust n10 folder has about 18 MiB of margin. Image size: Python
234 MB, Rust 167 MB (a 13 MB binary on Debian slim).

The servers at rest differ by about the same amount: after `/validate`, Python
uses 84–124 MiB and Rust 12–18 MiB. So the Rust gain is the runtime (the
Python interpreter and its libraries), not the import itself.

On macOS (peak RSS of the process, `ru_maxrss`). The macOS allocator keeps
freed memory, so these peaks are higher than on Linux for both servers.
Temporary disk is the peak size of the files under TMPDIR, plus the open
files already deleted (Starlette's upload spools). It is sampled every 0.1 s.

| n | Form | Python peak RSS | Rust peak RSS | Python time | Rust time | Python temp disk | Rust temp disk |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | folder | 403 MiB | 300 MiB | 1.7 s | 1.6 s | 16 MiB | 16 MiB |
| 10 | folder | 372–410 MiB | 262–296 MiB | 14.6–14.7 s | 14.2 s | 159 MiB | 159 MiB |
| 10 | zip | 407–415 MiB | 269–286 MiB | 14.8–14.9 s | 14.4 s | 242 MiB | 258 MiB |
| 20 | folder | 376–379 MiB | 252–273 MiB | 29.5–29.6 s | 28.1–28.3 s | 447 MiB | 318 MiB |
| 20 | zip | 361–362 MiB | 267–277 MiB | 29.7–29.9 s | 28.7–28.8 s | 482 MiB | 544 MiB |
| 80 | folder | 401 MiB (earlier run) | 268 MiB | 118 s (earlier run) | 115 s | not measured | 1.24 GiB |
| 80 | zip | 347 MiB (earlier run) | 273 MiB | 120 s (earlier run) | 118 s | not measured | 2.1 GiB |

The Python n80 lines come from an earlier run of the same benchmark. In this
run, the backend's own settings kept the 1 GiB cap for one part, so n80.zip
was refused.

With `WEB_DECODE=once` (one JPEG decode for both web versions), Rust takes
11.4 s at n10 and 92.5 s at n80, 20 % less. The Python backend can do the
same change.

What uses the memory in Rust: libjpeg-turbo keeps the DCT coefficients of the
whole image for a progressive JPEG, even when it decodes at 1/2 or 1/8 scale.
For the 34–40 Mpx photos of the benchmark (4:2:0), that is 100–120 MB. The
decoded pixels at 1/2 scale add 25–30 MB. The Rust process peak is this
decode plus about 25 MB. `jpeg-decoder` and `zune-jpeg` keep the same
coefficients (`zune-jpeg` has no scaled decode). To pass in 128m, a decoder
must keep only the coefficients that the scale uses (16 of 64 at 1/2 scale).
None of the three decoders measured here (`mozjpeg`, `jpeg-decoder`,
`zune-jpeg`) does this.

Time: the photos take about 95 % of the time, in libjpeg-turbo and libwebp
(the same C libraries as Pillow). Rust is not faster there.
