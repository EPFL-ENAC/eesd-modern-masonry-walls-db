"""
Dynaconf settings, read from the environment (and secrets/.env in dev)
"""

from dynaconf import Dynaconf, Validator
from enacit4r_contrib.bundle import MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES

settings = Dynaconf(
    envvar_prefix=False,
    load_dotenv=True,
    validators=[
        Validator("root_path", default=""),
        Validator(
            "contributions_repo", default="EPFL-ENAC/eesd-modern-masonry-walls-data"
        ),
        Validator("contributions_base", default="dev"),
        Validator(
            "dataset_path", default="data/ModernMasonryDatabase_EIA_Database.csv"
        ),
        Validator("contributions_reviewers", default=""),  # comma-separated logins
        Validator("contributions_max_open", default=25, cast=int),
        Validator("contributions_max_files", default=MAX_FILES, cast=int),
        # Upload limits in bytes: one file or archive, and all files. The files
        # stay on disk (TMPDIR), so these bound the disk, not the memory.
        Validator("contributions_max_file_bytes", default=MAX_FILE_BYTES, cast=int),
        Validator("contributions_max_total_bytes", default=MAX_TOTAL_BYTES, cast=int),
        Validator("github_app_id", default=None),
        Validator("github_app_private_key", default=None),
        Validator("github_app_installation_id", default=None),
        Validator("github_token", default=None),
        # Photos go to the Git LFS server of the data repository (its .lfsconfig).
        Validator(
            "lfs_url",
            default="https://enac-it-git-lfs.epfl.ch/api/EPFL-ENAC/"
            "eesd-modern-masonry-walls-data",
        ),
        Validator(
            "lfs_token_url",
            default="https://enac-it-sso2.epfl.ch/realms/EPFL/protocol/"
            "openid-connect/token",
        ),
        Validator("lfs_client_id", default=None),
        Validator("lfs_client_secret", default=None),
    ],
)
