"""
Entrypoint for the FastAPI application
"""

from fastapi import FastAPI

from modernmasonrydatabase import __name__ as title
from modernmasonrydatabase import __version__
from modernmasonrydatabase.config import settings
from modernmasonrydatabase.contribution_api import BodyLimit, contribution_routes
from modernmasonrydatabase.routers import root

app = FastAPI(title=title, version=__version__, root_path=settings.root_path)
# The files, plus 1 MiB for the multipart framing and the form fields.
app.add_middleware(BodyLimit, max_bytes=settings.contributions_max_total_bytes + 2**20)
app.include_router(root.router)
# No prefix: the ingress strips /api before the request reaches the app.
app.include_router(contribution_routes(settings))
