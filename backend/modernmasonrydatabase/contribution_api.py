"""
The contribution API: POST /validate and POST /contributions (enacit4r-contrib).

A contribution becomes a pull request that adds `submissions/<id>/` on the
contributions base branch of the data repository. The validator (`mmw_data`)
compares it with the dataset on that branch. When the LFS client credentials
are set, the upload takes photos: each photo and its WebP web versions go to
the Git LFS server, and the pull request holds their pointer files.

The files of a request stay on disk (in TMPDIR) and are read one at a time,
so the memory of a request does not grow with the size of the upload.
"""

import asyncio
import io
import logging
import posixpath
import time
from collections import defaultdict, deque
from collections.abc import Awaitable, Callable
from pathlib import Path

import httpx
from enacit4r_contrib.api import contribution_router, default_client_key
from enacit4r_contrib.bundle import MAX_TOTAL_BYTES, FileBundle
from enacit4r_contrib.github import GitHubRepo
from enacit4r_contrib.lfs import LfsStore, client_credentials, patterns, tracked
from enacit4r_contrib.pipeline import Pipeline
from enacit4r_contrib.repo import Repo
from enacit4r_contrib.sinks import GitHubPRSink
from fastapi import APIRouter, Depends, HTTPException, Request
from fastapi.responses import JSONResponse
from mmw_data.validate import (
    ALLOW,
    ALLOW_PHOTOS,
    PHOTO_FOLDERS,
    PHOTO_TYPES,
    REFERENCES_CSV,
    SKIP,
    WEB_WIDTHS,
    make_validator,
)
from PIL import Image, ImageOps
from starlette.datastructures import Headers

log = logging.getLogger(__name__)

DATASET_TTL = 600.0  # seconds
RATE_LIMIT = (30, 60)  # requests, seconds: per client, /validate and /contributions
# The library's cap on the files of one upload (2 GiB), plus the multipart framing.
MAX_BODY_BYTES = MAX_TOTAL_BYTES + 2**20


class BodyLimit:
    """ASGI middleware: answer 413 to a request body over `max_bytes`.

    It counts the bytes as they arrive, so a body sent without a
    Content-Length (chunked) is refused too, before Starlette spools more of
    it to disk.
    """

    def __init__(self, app, max_bytes: int = MAX_BODY_BYTES):
        self.app = app
        self.max_bytes = max_bytes

    async def __call__(self, scope, receive, send) -> None:
        if scope["type"] != "http":
            await self.app(scope, receive, send)
            return
        detail = f"Upload too large (max {self.max_bytes} bytes)"
        length = Headers(scope=scope).get("content-length", "")
        if length.isdigit() and int(length) > self.max_bytes:
            await JSONResponse({"detail": detail}, 413)(scope, receive, send)
            return
        read = 0

        async def counted():
            nonlocal read
            message = await receive()
            if message["type"] == "http.request":
                read += len(message.get("body", b""))
                if read > self.max_bytes:
                    # Raised inside the route that reads the body: FastAPI
                    # turns it into the 413 response.
                    raise HTTPException(413, detail)
            return message

        await self.app(scope, counted, send)


def prune(seen: dict[str, deque[float]], cutoff: float) -> None:
    """Drop the clients with no request since `cutoff`."""
    for key in [k for k, hits in seen.items() if not hits or hits[-1] <= cutoff]:
        del seen[key]


def request_limits(
    rate_limit: tuple[int, int] = RATE_LIMIT, max_clients: int = 10_000
) -> Callable[[Request], None]:
    """Refuse a client over the rate (429), on /validate and /contributions.

    The library limits /contributions only (10 per hour).
    """
    max_requests, window = rate_limit
    # Kept in this process, so each replica counts on its own. If several
    # replicas must share one limit, use a shared store (Redis).
    seen: dict[str, deque[float]] = defaultdict(deque)

    def check(request: Request) -> None:
        # The Submit page asks for its job every few seconds: not counted.
        if request.method == "GET" and "/contributions/jobs/" in request.url.path:
            return
        now = time.monotonic()
        if len(seen) > max_clients:
            prune(seen, now - window)
        hits = seen[default_client_key(request)]
        while hits and hits[0] <= now - window:
            hits.popleft()
        if len(hits) >= max_requests:
            raise HTTPException(429, "Too many requests. Try again later.")
        hits.append(now)

    return check


def dataset_url(settings, path: str | None = None) -> str:
    """The raw URL of the Database CSV, or of `path` beside it."""
    if path is None:
        path = settings.dataset_path
    else:
        path = posixpath.join(posixpath.dirname(settings.dataset_path), path)
    return (
        f"https://raw.githubusercontent.com/{settings.contributions_repo}/"
        f"{settings.contributions_base}/{path}"
    )


def fetch_dataset(url: str) -> Callable[[], Awaitable[bytes]]:
    async def load() -> bytes:
        async with httpx.AsyncClient(timeout=30) as client:
            response = await client.get(url)
            response.raise_for_status()
            return response.content

    return load


def cached(
    load: Callable[[], Awaitable[bytes]], ttl: float = DATASET_TTL
) -> Callable[[], Awaitable[bytes]]:
    """Keep the dataset for `ttl` seconds. A failed refresh keeps the old copy."""
    data: bytes | None = None
    loaded_at = 0.0

    async def get() -> bytes:
        nonlocal data, loaded_at
        if data is not None and time.monotonic() - loaded_at < ttl:
            return data
        try:
            data = await load()
            loaded_at = time.monotonic()
        except Exception:
            if data is None:
                # /validate has no handler for this: it answers 500.
                log.exception("could not load the reference dataset, cannot validate")
                raise
            log.warning(
                "could not refresh the reference dataset, keeping the cached copy",
                exc_info=True,
            )
        return data

    return get


def github_repo(settings) -> Repo | None:
    """The contributions repository, or None when no credentials are set."""
    app = (
        settings.github_app_id,
        settings.github_app_private_key,
        settings.github_app_installation_id,
    )
    if not (all(app) or settings.github_token):
        return None
    return GitHubRepo(
        settings.contributions_repo,
        app_id=app[0],
        private_key=app[1],
        installation_id=app[2],
        token=settings.github_token,
    )


def lfs_store(settings, client=None, token_client=None) -> LfsStore | None:
    """The LFS store of the data repository, or None when no LFS client
    credentials are set. Its patterns come from .gitattributes at submit time.
    `client` and `token_client` (httpx2) are for the tests."""
    if not (settings.lfs_client_id and settings.lfs_client_secret):
        return None
    credentials = client_credentials(
        settings.lfs_token_url,
        settings.lfs_client_id,
        settings.lfs_client_secret,
        client=token_client,
    )
    return LfsStore(settings.lfs_url, credentials, [], client=client)


WEBP_QUALITY = 85  # as frontend/scripts/optimize-images.ts


def web_version(photo: bytes | Path, width: int) -> bytes:
    """The photo (its content or its file) as WebP, `width` px wide at most and
    upright, like frontend/scripts/optimize-images.ts makes it."""
    with Image.open(io.BytesIO(photo) if isinstance(photo, bytes) else photo) as image:
        # A JPEG decodes at 1/2, 1/4 or 1/8 of its size when both sides stay
        # at least `width`: a 34 Mpx photo then needs 25 MB, not 100 MB. Both
        # sides, because the EXIF rotation can turn the height into the width.
        image.draft(None, (width, width))
        im = ImageOps.exif_transpose(image)
        if im.width > width:
            height = max(1, round(im.height * width / im.width))
            im = im.resize((width, height), Image.Resampling.LANCZOS)
        if im.mode not in ("RGB", "RGBA"):
            im = im.convert("RGBA" if "A" in im.getbands() else "RGB")
        out = io.BytesIO()
        im.save(out, "WEBP", quality=WEBP_QUALITY)
        return out.getvalue()


def is_photo(path: str) -> bool:
    return path.split("/")[0] in PHOTO_FOLDERS


def with_web_versions(bundle: FileBundle) -> FileBundle:
    """The bundle with each photo extension in lower case (the LFS patterns
    are) and the web versions of each photo beside it. One photo at a time:
    its web versions go to disk before the next one is decoded."""
    out = FileBundle(bundle.dir)
    for path in bundle:
        base, _, ext = path.rpartition(".")
        if not is_photo(path) or ext.lower() not in PHOTO_TYPES:
            out.files[path] = bundle.path(path)
            continue
        out.files[f"{base}.{ext.lower()}"] = bundle.path(path)
        for w in WEB_WIDTHS:
            out.add(f"{base}-{w}.webp", web_version(bundle.path(path), int(w)))
    return out


class PhotoSink:
    """Adds the web versions of the photos, then submits with `sink`, whose
    LfsStore uploads them. The LFS patterns come from .gitattributes on the
    base branch. A photo that no pattern tracks stops the submission: it must
    not go into git as a plain file."""

    def __init__(self, sink: GitHubPRSink):
        self.sink = sink

    async def submit(self, bundle, contributor, report):
        s = self.sink
        text = await s.repo.get_file(".gitattributes", ref=s.base)
        s.lfs.patterns = patterns(text.decode())
        bundle = await asyncio.to_thread(with_web_versions, bundle)
        for p in bundle:
            if is_photo(p) and not tracked(f"{s.folder}/id/{p}", s.lfs.patterns):
                raise ValueError(f"no LFS pattern of .gitattributes tracks {p}")
        return await s.submit(bundle, contributor, report)

    async def open_count(self) -> int:
        return await self.sink.open_count()


def contribution_routes(
    settings,
    repo: Repo | None = None,
    load_dataset: Callable[[], Awaitable[bytes]] | None = None,
    lfs: LfsStore | None = None,
    load_references: Callable[[], Awaitable[bytes]] | None = None,
) -> APIRouter:
    if repo is None:
        repo = github_repo(settings)
    if lfs is None:
        lfs = lfs_store(settings)
    load = load_dataset or fetch_dataset(dataset_url(settings))
    # The references of 01_references: one with no specimen yet is not new.
    refs = load_references or fetch_dataset(dataset_url(settings, REFERENCES_CSV))
    reviewers = [
        r.strip() for r in str(settings.contributions_reviewers).split(",") if r.strip()
    ]
    sink = GitHubPRSink(
        repo, base=settings.contributions_base, reviewers=reviewers, lfs=lfs
    )
    pipeline = Pipeline(
        make_validator(cached(load), cached(refs)),
        sink if lfs is None else PhotoSink(sink),
        max_open=settings.contributions_max_open,
    )
    # Without LFS, the upload drops the photos with a warning.
    if lfs is None:
        files = {"allow": ALLOW, "skip": SKIP}
    else:
        files = {"allow": ALLOW_PHOTOS, "ignore_case": True}
    router = APIRouter(dependencies=[Depends(request_limits())])

    @router.get("/limits")
    async def limits() -> dict[str, int]:
        """The upload limits, so that the Submit page can show them and refuse a file
        before it uploads it. They come from the settings: one source."""
        return {
            "max_files": settings.contributions_max_files,
            "max_file_bytes": settings.contributions_max_file_bytes,
            "max_total_bytes": settings.contributions_max_total_bytes,
        }

    router.include_router(
        contribution_router(
            pipeline,
            enabled=repo is not None,
            max_files=settings.contributions_max_files,
            max_file_bytes=settings.contributions_max_file_bytes,
            max_total_bytes=settings.contributions_max_total_bytes,
            # The proxy in front of the site cuts a request after 60 seconds:
            # the submission runs as a job that the Submit page polls.
            background=True,
            **files,
        )
    )
    return router
