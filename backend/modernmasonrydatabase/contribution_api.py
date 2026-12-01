"""
The contribution API: POST /validate and POST /contributions (enacit4r-contrib).

A contribution becomes a pull request that adds `submissions/<id>/` on the
contributions base branch of the data repository. The validator (`mmw_data`)
compares it with the dataset on that branch.
"""

import logging
import time
from collections import defaultdict, deque
from collections.abc import Awaitable, Callable

import httpx
from enacit4r_contrib.api import contribution_router, default_client_key
from enacit4r_contrib.github import GitHubRepo
from enacit4r_contrib.pipeline import Pipeline
from enacit4r_contrib.repo import Repo
from enacit4r_contrib.sinks import GitHubPRSink
from fastapi import APIRouter, Depends, HTTPException, Request
from fastapi.responses import JSONResponse
from mmw_data.validate import ALLOW, SKIP, make_validator
from starlette.datastructures import Headers

log = logging.getLogger(__name__)

DATASET_TTL = 600.0  # seconds
RATE_LIMIT = (30, 60)  # requests, seconds: per client, /validate and /contributions
# The library's cap on the files of one upload (200 MiB), plus the multipart framing.
MAX_BODY_BYTES = 201 * 2**20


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
    # ponytail: kept in this process, so each replica counts on its own. Use a
    # shared store (Redis) if several replicas must share one limit.
    seen: dict[str, deque[float]] = defaultdict(deque)

    def check(request: Request) -> None:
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


def dataset_url(settings) -> str:
    return (
        f"https://raw.githubusercontent.com/{settings.contributions_repo}/"
        f"{settings.contributions_base}/{settings.dataset_path}"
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


def contribution_routes(
    settings,
    repo: Repo | None = None,
    load_dataset: Callable[[], Awaitable[bytes]] | None = None,
) -> APIRouter:
    if repo is None:
        repo = github_repo(settings)
    load = load_dataset or fetch_dataset(dataset_url(settings))
    reviewers = [
        r.strip() for r in str(settings.contributions_reviewers).split(",") if r.strip()
    ]
    sink = GitHubPRSink(repo, base=settings.contributions_base, reviewers=reviewers)
    pipeline = Pipeline(
        make_validator(cached(load)),
        sink,
        max_open=settings.contributions_max_open,
    )
    router = APIRouter(dependencies=[Depends(request_limits())])
    router.include_router(
        contribution_router(pipeline, enabled=repo is not None, allow=ALLOW, skip=SKIP)
    )
    return router
