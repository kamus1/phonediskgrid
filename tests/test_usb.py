import asyncio
import gc
import io
import json
import tarfile
import threading
import time
import urllib.error
import urllib.request
import weakref

import pytest
from fake_iphone import FakeAfc, FakeManager, FakePhone, U, it, listing


def counts():
    return {"files": 0, "bytes": 0}


def test_walks_everything_and_does_not_count_what_is_only_in_icloud():
    afc = FakeAfc({"/DCIM/100APPLE/a.heic": 1024, "/DCIM/100APPLE/icloud.heic": 9000, "/x.bin": 512, "/Priv/z": 5}, forbidden=["/Priv"])
    a = counts()
    files, skipped = asyncio.run(it.walk_media(afc, a))
    assert sorted(files) == [["/DCIM/100APPLE/a.heic", 1024, 1024], ["/DCIM/100APPLE/icloud.heic", 0, 9000], ["/x.bin", 512, 512]]
    assert skipped == 1 and a == {"files": 3, "bytes": 1536}


def test_fails_instead_of_hanging_when_the_cable_is_pulled_out():
    afc = FakeAfc({f"/d{i}/f{j}": 10 for i in range(20) for j in range(20)}, cut_after=50)
    with pytest.raises(ConnectionResetError):
        asyncio.run(asyncio.wait_for(it.walk_media(afc, counts()), 5))


def test_app_folders():
    apps = {"net.w": {"CFBundleDisplayName": "\u200eW", "Path": f"/private/var/containers/Bundle/Application/{U[0]}/W.app", "GroupContainers": {"g": f"/x/{U[1].lower()}"}}, "none": {}}
    assert it.app_folders(apps) == {U[0]: "W", U[1]: "W"}


@pytest.fixture
def server(monkeypatch):
    monkeypatch.setattr(it, "CrashReportsManager", FakeManager)
    s = it.start(FakePhone())
    threading.Thread(target=s.serve_forever, daemon=True).start()
    yield s
    s.shutdown()


def ask(s, path, method="GET", **headers):
    r = urllib.request.Request(f"http://{s.host}{path}", method=method, headers={"X-Key": s.key, **headers})
    return urllib.request.urlopen(r, timeout=10).read()


@pytest.mark.parametrize("headers", [{"X-Key": "wrong"}, {"X-Key": ""}, {"Host": "evil.com"}])
def test_gives_nothing_without_the_key_or_for_another_host(server, headers):
    for method, path in [("GET", "/api/device"), ("GET", "/api/reports"), ("GET", "/api/report?name=/x"), ("POST", "/api/scan")]:
        with pytest.raises(urllib.error.HTTPError) as e:
            ask(server, path, method, **headers)
        assert e.value.code == 403


def test_whole_scan(server):
    ask(server, "/api/scan", "POST")
    for _ in range(100):
        d = json.loads(ask(server, "/api/scan"))
        if d["result"]:
            break
        time.sleep(0.05)
    assert len(d["result"]["files"]) == 913 and d["error"] is None


def test_downloads_a_report_stored_as_a_folder(server):
    t = tarfile.open(fileobj=io.BytesIO(ask(server, "/api/report?name=/FilesystemMeta-2026-12-30.fsmeta")))
    n = "FilesystemMeta-2026-12-30.fsmeta/private_var_mobile-1.fslisting"
    assert t.extractfile(n).read() == listing()
    assert ask(server, "/api/report?name=/other.ips") == b"x"


def test_download_survives_the_garbage_collector(server):
    async def download(name):
        yield b"first "
        loop = asyncio.get_running_loop()
        answer = loop.create_future()
        weak = weakref.ref(answer)  # asyncio streams also hold their reader weakly

        def arrive():
            gc.collect()
            if weak():
                weak().set_result(None)

        loop.call_later(0.2, arrive)
        await answer
        yield b"second"

    server.phone.download = download
    assert ask(server, "/api/report?name=/x") == b"first second"


def test_missing_report_gives_a_clear_error(server):
    with pytest.raises(urllib.error.HTTPError) as e:
        ask(server, "/api/report?name=/nothing")
    assert e.value.code == 500 and "iPhone" in e.value.read().decode()


@pytest.mark.parametrize("system, installed, state", [("linux", None, "no_service"), ("linux", "/usr/bin/usbmuxd", "none"), ("win32", None, "no_service")])
def test_tells_when_usbmuxd_is_missing(monkeypatch, system, installed, state):
    monkeypatch.setattr(it.sys, "platform", system)
    monkeypatch.setattr(it.shutil, "which", lambda *a, **k: installed)
    async def fail():
        raise it.ConnectionFailedToUsbmuxdError()
    monkeypatch.setattr(it.usbmux, "list_devices", fail)
    t = it.Phone()

    async def run():
        await t._check()
    with asyncio.Runner() as r:
        r.run(run())
    assert t.state == state
