FROM python:3.12-alpine AS build-stage
WORKDIR /app
COPY --from=ghcr.io/astral-sh/uv:latest /uv /usr/local/bin/uv
ENV UV_LINK_MODE=copy UV_COMPILE_BYTECODE=1
# uv needs git to fetch git dependencies (enacit4r-contrib, once published).
RUN apk add --no-cache git

# Layer 1: deps only, cached until pyproject.toml / uv.lock change
COPY pyproject.toml uv.lock /app/
RUN uv sync --frozen --no-dev --no-install-project

# Layer 2: the project
COPY README.md /app/
COPY ./modernmasonrydatabase /app/modernmasonrydatabase
RUN uv pip install --no-deps . \
    && test -d /app/.venv/lib/python3.12/site-packages/modernmasonrydatabase


# Alpine, not Debian slim: Debian leaves HIGH CVEs without a fix (openssl,
# util-linux, sqlite), which fail the Trivy gate of the deploy workflow.
FROM python:3.12-alpine AS production-stage
# The alpine base lags Alpine's package repo: take every fixed package.
RUN apk upgrade --no-cache
EXPOSE 8000
WORKDIR /app
COPY --from=build-stage /app/.venv /app/.venv

# The ingress strips /api before the request reaches the app; root_path keeps
# the OpenAPI docs pointing at /api/openapi.json.
ENV PATH="/app/.venv/bin:${PATH}" \
    PYTHONUNBUFFERED=1 \
    ROOT_PATH=/api

# nobody: the app writes no file, uploads spool to /tmp.
USER 65534
CMD [ "uvicorn", "modernmasonrydatabase.main:app", "--host", "0.0.0.0", "--port", "8000" ]
