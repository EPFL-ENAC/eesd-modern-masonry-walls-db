"""The backend's contribution routes, wired for the benchmark: no network.

    python bench/server.py PORT

- GitHub: an in-memory FakeRepo whose `dev` branch holds the test .gitattributes.
- Reference dataset: the test fixtures (same 76-column header as the dataset).
- Git LFS: the real LfsStore and token client, pointed at LFS_URL and
  LFS_TOKEN_URL (the fake LFS server of bench/run.py).
- BENCH_LIMITS=lifted raises the upload caps (file count, bytes per file, total
  bytes, request body) to 1 GiB-plus, to measure past them.

Everything else is the code that runs in production: BodyLimit, the library's
upload reading and checks, PhotoSink and its WebP web versions.
"""

import functools
import os
import sys
from pathlib import Path

import uvicorn
from enacit4r_contrib import api
from enacit4r_contrib.testing import FakeRepo
from fastapi import FastAPI
from mmw_data.validate import DATABASE_CSV, REFERENCES_CSV

from modernmasonrydatabase import contribution_api
from modernmasonrydatabase.config import settings

FIXTURES = Path(__file__).resolve().parent.parent / "tests" / "fixtures"
LIFTED = 4 * 2**30


def reader(path: Path):
    async def load() -> bytes:
        return path.read_bytes()

    return load


def make_app() -> FastAPI:
    limits = os.environ.get("BENCH_LIMITS", "default")
    body_max = contribution_api.MAX_BODY_BYTES
    if limits == "lifted":
        body_max = LIFTED
        contribution_api.contribution_router = functools.partial(
            api.contribution_router,
            max_files=100_000,
            max_file_bytes=LIFTED,
            max_total_bytes=LIFTED,
        )
    elif limits != "default":
        raise SystemExit(f"BENCH_LIMITS must be default or lifted, not {limits!r}")
    s = settings.dynaconf_clone()
    for key in ("github_app_id", "github_app_private_key", "github_token"):
        s.set(key, None)
    s.set("contributions_base", "dev")
    gitattributes = (FIXTURES / "gitattributes").read_bytes()
    repo = FakeRepo(branches={"dev": {".gitattributes": gitattributes}})
    app = FastAPI()
    app.add_middleware(contribution_api.BodyLimit, max_bytes=body_max)
    app.include_router(
        contribution_api.contribution_routes(
            s,
            repo=repo,
            load_dataset=reader(FIXTURES / DATABASE_CSV),
            lfs=contribution_api.lfs_store(s),
            load_references=reader(FIXTURES / REFERENCES_CSV),
        )
    )
    return app


if __name__ == "__main__":
    for key in ("LFS_URL", "LFS_TOKEN_URL", "LFS_CLIENT_ID", "LFS_CLIENT_SECRET"):
        if not os.environ.get(key):
            raise SystemExit(f"{key} is not set")
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8000
    uvicorn.run(make_app(), host="0.0.0.0", port=port, log_level="warning")
