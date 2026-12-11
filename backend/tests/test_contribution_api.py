import asyncio
import base64
import csv
import hashlib
import io
import json
import tempfile
from collections import Counter, deque
from pathlib import Path
from urllib.parse import parse_qsl

import httpx
import httpx2
import pytest
from enacit4r_contrib.bundle import FileBundle
from enacit4r_contrib.lfs import pointer
from enacit4r_contrib.testing import FakeRepo
from fastapi import FastAPI
from mmw_data.validate import DATABASE_CSV, REFERENCES_CSV, main
from PIL import Image

from modernmasonrydatabase.config import settings
from modernmasonrydatabase.contribution_api import (
    BodyLimit,
    contribution_routes,
    dataset_url,
    lfs_store,
    prune,
    web_version,
)

# From the data repository: the 4 header rows, the row of N_id 227 with its
# curve CSVs, and the row of N_id 1. Row 1 leaves "Crack measurements" blank,
# so the validator does not require that column. Plus the References CSV.
# The tests need no network.
DATA = Path(__file__).parent / "fixtures"
DATASET = (DATA / DATABASE_CSV).read_bytes()
REFERENCES = (DATA / REFERENCES_CSV).read_bytes()
NAME = "SW0.1-new"


def _rows(data: bytes) -> list[list[str]]:
    return list(csv.reader(io.StringIO(data.decode("utf-8-sig"))))


def _csv(rows: list[list[str]]) -> bytes:
    out = io.StringIO()
    csv.writer(out, lineterminator="\r\n").writerows(rows)
    return ("\ufeff" + out.getvalue()).encode()


HEADER = _rows(DATASET)[:4]
COL = {n.strip(): j for j, n in enumerate(HEADER[3])}  # first occurrence


def _example() -> list[str]:
    row = next(r for r in _rows(DATASET)[4:] if r[0] == "227")
    row = ["", *row[1:4], NAME, *row[5:]]
    # SW0.1 has a crack method, which needs a photo the upload does not take yet.
    row[HEADER[3].index("Crack measurements")] = ""
    return row


def _kit(*rows: list[str]) -> dict[str, bytes]:
    bundle = {DATABASE_CSV: _csv(HEADER + list(rows or [_example()]))}
    bundle["README.txt"] = b"note"
    for p in DATA.glob("0[2-6]_*/*_0227*.csv"):
        rel = p.relative_to(DATA).as_posix().replace("0227", NAME)
        bundle[rel] = p.read_bytes()
    return bundle


CONTRIBUTOR = {"name": "Ada Tester", "email": "ada@example.org", "institution": "Lab"}


def _settings(**values):
    s = settings.dynaconf_clone()
    keys = ("github_app_id", "github_app_private_key", "github_token")
    for key in keys + ("lfs_client_id", "lfs_client_secret"):
        s.set(key, None)
    for key, value in values.items():
        s.set(key, value)
    return s


def _client(repo=None, calls=None, lfs=None, **values) -> httpx.AsyncClient:
    async def load() -> bytes:
        if calls is not None:
            calls.append(1)
        return DATASET

    async def refs() -> bytes:
        return REFERENCES

    app = FastAPI()
    app.include_router(
        contribution_routes(_settings(**values), repo, load, lfs, load_references=refs)
    )
    return httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app), base_url="http://test"
    )


async def _submit(c: httpx.AsyncClient, **form) -> httpx.Response:
    """POST /contributions, then the answer of its job when the server starts one."""
    r = await c.post("/contributions", **form)
    if r.status_code != 202:
        return r
    while True:
        job = (await c.get(f"/contributions/jobs/{r.json()['job']}")).json()
        if job["state"] == "done":
            return httpx.Response(job["status"], json=job["result"])
        await asyncio.sleep(0.01)


def _files(bundle: dict[str, bytes]) -> list:
    return [("files", (f"masonry_walls/{p}", data)) for p, data in bundle.items()]


async def test_validate_and_contribute_open_a_pr(tmp_path):
    repo = FakeRepo()
    async with _client(repo) as c:
        r = await c.post("/validate", files=_files(_kit()))
        assert r.status_code == 200
        assert r.json()["valid"] is True
        r = await _submit(c, data=CONTRIBUTOR, files=_files(_kit()))
    assert r.status_code == 201, r.text
    id_ = r.json()["id"]
    assert len(repo.pulls) == 1
    assert repo.pulls[0]["base"] == "dev"
    files = repo.commits[0]["files"]
    assert all(p.startswith(f"submissions/{id_}/") for p in files)
    assert f"submissions/{id_}/{DATABASE_CSV}" in files
    assert f"submissions/{id_}/02_fd_curve/fd_curve_SW0.1-new.csv" in files
    for path, data in files.items():
        (tmp_path / path).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / path).write_bytes(data)
    folder = str(tmp_path / "submissions" / id_)
    assert main([folder, "--dataset", str(DATA / DATABASE_CSV)]) == 0


async def test_reference_of_01_references_is_not_new():
    """(2027c) is in 01_references but no specimen of the fixture has it."""
    row = _example()
    row[COL["Reference"]] = "Inzunza Araya et al. (2027c)"
    async with _client() as c:
        r = await c.post("/validate", files=_files(_kit(row)))
    assert r.status_code == 200
    assert r.json()["valid"] is True
    assert r.json()["issues"] == [], r.text


def test_references_url_is_beside_the_dataset():
    url = dataset_url(_settings(), REFERENCES_CSV)
    assert url.endswith("/data/01_references/ModernMasonryDatabase_EIA_References.csv")


async def test_filled_n_id_is_refused():
    row = _example()
    row[COL["N_id"]] = "999"
    repo = FakeRepo()
    async with _client(repo) as c:
        r = await _submit(c, data=CONTRIBUTOR, files=_files(_kit(row)))
    assert r.status_code == 422
    assert any("N_id" in i["message"] for i in r.json()["issues"]), r.text
    assert repo.pulls == []


async def test_no_credentials_closes_contributions_only():
    async with _client() as c:
        assert (await c.post("/validate", files=_files(_kit()))).status_code == 200
        r = await _submit(c, data=CONTRIBUTOR, files=_files(_kit()))
    assert r.status_code == 503


async def test_dataset_is_cached():
    calls = []
    async with _client(calls=calls) as c:
        for _ in range(2):
            assert (await c.post("/validate", files=_files(_kit()))).status_code == 200
    assert calls == [1]


async def test_photos_are_skipped_not_committed():
    repo = FakeRepo()
    bundle = _kit(_example()) | {"07_fig_setup/fig_setup_SW0.1-new.jpg": b"\xff\xd8"}
    person = {"name": "Ada", "email": "ada@example.org", "institution": "EPFL"}
    async with _client(repo) as client:
        r = await _submit(client, files=_files(bundle), data=person)
    assert r.status_code == 201
    skipped = [i for i in r.json()["issues"] if i["file"].startswith("07_")]
    assert [i["severity"] for i in skipped] == ["warning"]
    assert not any(p.endswith(".jpg") for p in repo.commits[0]["files"])


async def test_requests_are_limited():
    async with _client() as c:
        codes = [(await c.post("/validate")).status_code for _ in range(31)]
    assert codes[:30] == [200] * 30
    assert codes[30] == 429


async def test_a_submission_is_a_job_and_its_polls_are_not_limited():
    async with _client(FakeRepo()) as c:
        r = await c.post("/contributions", data=CONTRIBUTOR, files=_files(_kit()))
        assert r.status_code == 202, r.text
        url = f"/contributions/jobs/{r.json()['job']}"
        codes = [(await c.get(url)).status_code for _ in range(40)]
        assert codes == [200] * 40
        while (job := (await c.get(url)).json())["state"] != "done":
            await asyncio.sleep(0.01)
    assert job["status"] == 201
    assert job["result"]["url"]


def test_idle_clients_are_pruned():
    seen = {"idle": deque([1.0]), "empty": deque(), "active": deque([1.0, 9.0])}
    prune(seen, cutoff=5.0)
    assert list(seen) == ["active"]


async def test_large_bodies_are_refused():
    body = (
        b'--b\r\nContent-Disposition: form-data; name="files"; filename="x/a.csv"'
        b"\r\n\r\n" + b"x" * 2000 + b"\r\n--b--\r\n"
    )

    async def chunks():  # no Content-Length: sent chunked
        for i in range(0, len(body), 600):
            yield body[i : i + 600]

    app = FastAPI()
    app.add_middleware(BodyLimit, max_bytes=1000)
    app.include_router(contribution_routes(_settings(), None, None))
    multipart = {"content-type": "multipart/form-data; boundary=b"}
    async with httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app), base_url="http://test"
    ) as c:
        r = await c.post("/validate", headers=multipart, content=body)
        assert r.status_code == 413
        r = await c.post("/validate", headers=multipart, content=chunks())
        assert r.status_code == 413, r.text
        assert "too large" in r.json()["detail"]
        assert (await c.post("/validate")).status_code == 200


GITATTRIBUTES = (DATA / "gitattributes").read_bytes()


def _jpeg(width=64, height=32, orientation=None) -> bytes:
    out = io.BytesIO()
    exif = Image.Exif()
    if orientation:
        exif[0x0112] = orientation
    Image.new("RGB", (width, height), "red").save(out, "JPEG", exif=exif)
    return out.getvalue()


class FakeSso:
    """The Keycloak token endpoint: a new token for each client credentials grant."""

    def __init__(self):
        self.grants = []

    def __call__(self, request: httpx2.Request) -> httpx2.Response:
        form = dict(parse_qsl(request.content.decode()))
        self.grants.append((form, request.headers.get("authorization")))
        return httpx2.Response(200, json={"access_token": f"jwt{len(self.grants)}"})


class FakeLfs:
    """The LFS server: batch API and basic transfer, checks the SHA256."""

    def __init__(self):
        self.objects: dict[str, bytes] = {}
        self.auth: set[str] = set()

    def __call__(self, request: httpx2.Request) -> httpx2.Response:
        self.auth.add(request.headers.get("authorization", ""))
        url = str(request.url)
        if url.endswith("/objects/batch"):
            objects = json.loads(request.content)["objects"]
            for o in objects:
                o["actions"] = {"upload": {"href": f"{url}/../object/{o['oid']}"}}
            return httpx2.Response(200, json={"objects": objects})
        if request.method == "PUT":
            oid = url.rsplit("/", 1)[-1]
            assert hashlib.sha256(request.content).hexdigest() == oid
            self.objects[oid] = request.content
            return httpx2.Response(200)
        return httpx2.Response(404)


def _lfs(sso: FakeSso, server: FakeLfs, **values):
    values = {"lfs_client_id": "lfs:EPFL-ENAC:write", "lfs_client_secret": "x"} | values
    return lfs_store(
        _settings(**values),
        client=httpx2.AsyncClient(transport=httpx2.MockTransport(server)),
        token_client=httpx2.AsyncClient(transport=httpx2.MockTransport(sso)),
    )


def _photo_kit() -> dict[str, bytes]:
    row = _example()
    row[HEADER[3].index("Crack measurements")] = "DIC"
    return _kit(row) | {
        f"07_fig_setup/fig_setup_{NAME}.JPG": _jpeg(),
        f"10_fig_cracks/fig_cracks_{NAME}.png": _png(),
    }


def _png() -> bytes:
    out = io.BytesIO()
    Image.new("RGBA", (40, 20)).save(out, "PNG")
    return out.getvalue()


def test_no_lfs_credentials_no_lfs_store():
    assert lfs_store(_settings()) is None
    assert lfs_store(_settings(lfs_client_id="id")) is None


async def test_photos_go_to_lfs_and_the_pr_holds_pointers(tmp_path):
    sso, server = FakeSso(), FakeLfs()
    repo = FakeRepo(branches={"dev": {".gitattributes": GITATTRIBUTES}})
    bundle = _photo_kit()
    async with _client(repo, lfs=_lfs(sso, server)) as c:
        r = await c.post("/validate", files=_files(bundle))
        assert r.json() == {"valid": True, "issues": []}, r.text
        r = await _submit(c, data=CONTRIBUTOR, files=_files(bundle))
    assert r.status_code == 201, r.text
    sub = f"submissions/{r.json()['id']}"
    files = repo.commits[0]["files"]
    photos = {p: d for p, d in files.items() if "/fig_" in p}
    assert sorted(p.removeprefix(sub + "/") for p in photos) == [
        f"07_fig_setup/fig_setup_{NAME}-1920.webp",
        f"07_fig_setup/fig_setup_{NAME}-512.webp",
        f"07_fig_setup/fig_setup_{NAME}.jpg",
        f"10_fig_cracks/fig_cracks_{NAME}-1920.webp",
        f"10_fig_cracks/fig_cracks_{NAME}-512.webp",
        f"10_fig_cracks/fig_cracks_{NAME}.png",
    ]
    # Each photo is a pointer to an object the LFS server holds.
    assert {pointer(o) for o in server.objects.values()} == set(photos.values())
    jpeg = bundle[f"07_fig_setup/fig_setup_{NAME}.JPG"]
    assert photos[f"{sub}/07_fig_setup/fig_setup_{NAME}.jpg"] == pointer(jpeg)
    # The client ID keeps its colons: it goes in the form body, not in Basic auth.
    form = {
        "grant_type": "client_credentials",
        "client_id": "lfs:EPFL-ENAC:write",
        "client_secret": "x",
    }
    assert sso.grants == [(form, None)]
    assert server.auth == {"Basic " + base64.b64encode(b"git:jwt1").decode()}
    # The data repository's check of the pull request passes on the pointers.
    for path, data in files.items():
        (tmp_path / path).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / path).write_bytes(data)
    assert main([str(tmp_path / sub), "--dataset", str(DATA / DATABASE_CSV)]) == 0


async def test_an_untracked_photo_stops_the_submission():
    sso, server = FakeSso(), FakeLfs()
    no_webp = b"".join(
        line for line in GITATTRIBUTES.splitlines(True) if b".webp" not in line
    )
    repo = FakeRepo(branches={"dev": {".gitattributes": no_webp}})
    async with _client(repo, lfs=_lfs(sso, server)) as c:
        r = await _submit(c, data=CONTRIBUTOR, files=_files(_photo_kit()))
    assert r.status_code == 502
    assert repo.commits == [] and server.objects == {}


def test_web_version_decodes_a_large_jpeg_at_a_reduced_size(monkeypatch):
    from modernmasonrydatabase import contribution_api

    sizes = []
    transpose = contribution_api.ImageOps.exif_transpose

    def spy(image):
        sizes.append(image.size)
        return transpose(image)

    monkeypatch.setattr(contribution_api.ImageOps, "exif_transpose", spy)
    out = Image.open(io.BytesIO(web_version(_jpeg(4000, 3000), 512)))
    assert sizes == [(1000, 750)]  # 1/4: 1/8 would give 375 < 512
    assert out.size == (512, 384)


def test_web_version_is_upright_and_never_larger():
    # EXIF orientation 6: the camera held the photo turned by 90 degrees.
    big = Image.open(io.BytesIO(web_version(_jpeg(3000, 1000, orientation=6), 1920)))
    assert big.format == "WEBP" and big.size == (1000, 3000)
    big = Image.open(io.BytesIO(web_version(_jpeg(3000, 1000), 512)))
    assert big.size == (512, 171)
    small = Image.open(io.BytesIO(web_version(_png(), 512)))
    assert small.size == (40, 20) and small.mode == "RGBA"


def test_web_version_reads_a_photo_file(tmp_path):
    jpeg = _jpeg(3000, 1000, orientation=6)
    (tmp_path / "photo").write_bytes(jpeg)
    assert web_version(tmp_path / "photo", 512) == web_version(jpeg, 512)


async def test_photo_files_stay_on_disk_and_are_removed(tmp_path, monkeypatch):
    # The request writes its files to TMPDIR, then removes them.
    monkeypatch.setattr(tempfile, "tempdir", str(tmp_path))
    reads = []
    read = FileBundle.__getitem__

    def spy(bundle, path):
        reads.append(path)
        return read(bundle, path)

    def all_at_once(bundle):
        raise AssertionError("items() and values() read every file at once")

    monkeypatch.setattr(FileBundle, "__getitem__", spy)
    monkeypatch.setattr(FileBundle, "items", all_at_once)
    monkeypatch.setattr(FileBundle, "values", all_at_once)
    sso, server = FakeSso(), FakeLfs()
    repo = FakeRepo(branches={"dev": {".gitattributes": GITATTRIBUTES}})
    bad = _photo_kit() | {f"07_fig_setup/fig_setup_{NAME}.JPG": b"not a photo"}
    async with _client(repo, lfs=_lfs(sso, server)) as c:
        r = await c.post("/validate", files=_files(bad))
        # The photo check still reads each photo.
        assert {"message": "not a JPG image"}.items() <= r.json()["issues"][0].items()
        r = await _submit(c, data=CONTRIBUTOR, files=_files(_photo_kit()))
        assert r.status_code == 201, r.text
    # The checker read each photo once, on its own, in both requests.
    photos = Counter(p for p in reads if "fig_" in p)
    assert len(photos) == 2 and set(photos.values()) == {2}
    assert list(tmp_path.iterdir()) == []


async def test_an_untracked_photo_leaves_no_file(tmp_path, monkeypatch):
    monkeypatch.setattr(tempfile, "tempdir", str(tmp_path))
    no_webp = b"".join(
        line for line in GITATTRIBUTES.splitlines(True) if b".webp" not in line
    )
    repo = FakeRepo(branches={"dev": {".gitattributes": no_webp}})
    async with _client(repo, lfs=_lfs(FakeSso(), FakeLfs())) as c:
        r = await _submit(c, data=CONTRIBUTOR, files=_files(_photo_kit()))
    assert r.status_code == 502
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize(
    "limit, message",
    [
        ({"contributions_max_total_bytes": 10}, "Upload too large"),
        ({"contributions_max_files": 0}, "Too many files"),
    ],
)
async def test_the_upload_limits_are_settings(limit, message):
    app = FastAPI()
    app.include_router(contribution_routes(_settings(**limit), None, None))
    async with httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app), base_url="http://test"
    ) as c:
        r = await c.post("/validate", files=_files({"a.csv": b"12345678901"}))
    assert r.status_code == 400 and message in r.json()["detail"]


async def test_the_limits_route_gives_the_settings():
    """The Submit page shows these limits and refuses a file over them."""
    values = {
        "contributions_max_files": 7,
        "contributions_max_file_bytes": 1000,
        "contributions_max_total_bytes": 5000,
    }
    async with _client(**values) as c:
        r = await c.get("/limits")
    assert r.status_code == 200
    assert r.json() == {"max_files": 7, "max_file_bytes": 1000, "max_total_bytes": 5000}
