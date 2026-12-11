"""The Python backend for the benchmark, in its own Docker image:

    python /bench/python_server.py PORT

It is `modernmasonrydatabase.main` with two changes, because the backend has
no setting for them: the GitHub client talks to GITHUB_API_URL, and the
reference dataset comes from GITHUB_RAW_URL (the fakes of bench/run.py).
Everything else is the code and the settings of production.
"""

import os
import sys

import uvicorn
from enacit4r_contrib.github import GitHubRepo
from fastapi import FastAPI
from githubkit import GitHub, TokenAuthStrategy
from mmw_data.validate import REFERENCES_CSV
from modernmasonrydatabase.config import settings
from modernmasonrydatabase.contribution_api import (
    BodyLimit,
    contribution_routes,
    dataset_url,
    fetch_dataset,
)
from modernmasonrydatabase.routers import root


def make_app() -> FastAPI:
    raw = os.environ["GITHUB_RAW_URL"].rstrip("/")

    def load(path: str | None = None):
        url = dataset_url(settings, path)
        return fetch_dataset(url.replace("https://raw.githubusercontent.com", raw))

    # As GitHubRepo builds it, plus the base URL.
    github = GitHub(
        TokenAuthStrategy(settings.github_token),
        base_url=os.environ["GITHUB_API_URL"],
        timeout=30,
    )
    app = FastAPI()
    app.add_middleware(
        BodyLimit, max_bytes=settings.contributions_max_total_bytes + 2**20
    )
    app.include_router(root.router)
    app.include_router(
        contribution_routes(
            settings,
            repo=GitHubRepo(settings.contributions_repo, github=github),
            load_dataset=load(),
            load_references=load(REFERENCES_CSV),
        )
    )
    return app


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8000
    uvicorn.run(make_app(), host="0.0.0.0", port=port, log_level="warning")
