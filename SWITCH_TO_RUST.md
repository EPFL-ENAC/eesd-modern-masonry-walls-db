# The Python backend, and the switch to Rust

This branch (`python-backend`) keeps the Python backend of the Modern
Masonry Database as it was on 11.12.2026, at commit `fdd8d93` of `dev`.
After that commit, `dev` has only the Rust backend. This file tells why
the project changed, what changed, and how to use this branch.

## Why

The backend has one heavy task: a contribution with photos. It reads an
upload and checks the CSV files. It makes two WebP versions of each
photo and sends the photos to the Git LFS server. Then it opens a
review request on GitHub. The pod has a memory limit, and the memory request is equal to
the limit.

We ported the backend to Rust. On 11.12.2026, we sent the same
submission to the two backends on the dev cluster. The submission is a
zip of 135 MB with 10 tests and 40 photos.

| Measure                                   | Python     | Rust       |
| ----------------------------------------- | ---------- | ---------- |
| Idle memory of the server process         | 71 MiB     | 6 MiB      |
| Idle memory of the pod (`kubectl top`)    | 65 MiB     | 2 MiB      |
| Peak memory of the server process         | 240 MiB    | 154 MiB    |
| Peak of the pod counter (with file cache) | 368 MiB    | 301 MiB    |
| Time of the submission job                | about 45 s | about 30 s |
| Image, compressed                         | 45.6 MB    | 5.2 MB     |

The numbers come from one run of Python and two runs of Rust. The photo
work uses the same C libraries (libjpeg, libwebp) in the two backends,
so the peak does not go below about 150 MiB.

## What changed

- `backend/` on `dev` is the Rust service (it was `backend-rs/` during
  the comparison). It has the same routes, the same JSON and the same
  status codes as the Python service.
- The Rust service contains its own port of three Python parts: the
  routes and the GitHub client of the library `enacit4r-contrib`, and
  the validator of `mmw_data`.
- The Python validator did not go away. The data repository
  (`eesd-modern-masonry-walls-data`) uses it in its CI and in its
  ingest. A script, `bench/diff_validate.py` in the Rust folder,
  compares the two validators on the same folders: 59 of 59 folders
  gave the same issues.
- The known differences between the two backends are in the README of
  the Rust folder on `dev`. Two examples: the Rust service has no
  `/docs` page, and it refuses a CMYK JPEG photo.

## What is on this branch

- `backend/`: the FastAPI service. It pins `enacit4r-contrib` 0.9.0 and
  `mmw-data` `tools-0.4.2`. A submission runs as a background job
  (`contribution_router(background=True)`).
- `backend-rs/`: the Rust port, as it was at the time of the switch.
- The frontend and the workflows of that commit.

The branch gets no updates. The Dependabot file and the deploy
workflow of `dev` do not apply to it.

## How to run the Python backend

```bash
cd backend
uv sync
uv run pytest -q
uv run uvicorn modernmasonrydatabase.main:app --port 8000
```

The file `backend/modernmasonrydatabase/config.py` lists the names of
the configuration. The Rust service reads the same names from the
environment.

## How to go back to Python

1. Copy `backend/` of this branch over `backend/` of `dev`.
2. Restore the `backend` jobs of `.github/workflows/ci.yml`, the
   `uv` and `docker` entries of `.github/dependabot.yml` and the
   backend hook of `lefthook.yml` from this branch.
3. Merge into `dev`. The deploy workflow builds the image from
   `backend/Dockerfile`, and the cluster runs it. The configuration
   repository needs no change, because the image name stays `backend`.

The Submit page needs no change: the two backends give the same
answers.
