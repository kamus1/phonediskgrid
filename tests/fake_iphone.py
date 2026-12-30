"""Simulated iPhone to try the program without a cable. Use: python tests/fake_iphone.py"""
import contextlib
import posixpath
import sys
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
import iphone_treesize as it
from pymobiledevice3.exceptions import AfcException, AfcFileNotFoundError

U = ["AAAAAAAA-1111-2222-3333-444444444444", "BBBBBBBB-1111-2222-3333-444444444444"]


class FakeAfc:
    def __init__(self, files, forbidden=(), cut_after=None):
        self.a, self.forbidden, self.cut_after, self.n, self.opened = files, set(forbidden), cut_after, 0, {}
        self.dirs = {"/"}
        for r in files:
            while (r := posixpath.dirname(r)) != "/":
                self.dirs.add(r)

    async def listdir(self, d):
        if d in self.forbidden:
            raise AfcException("no permission", 10)
        return sorted({r[len(d.rstrip("/")) + 1 :].split("/")[0] for r in [*self.a, *self.dirs] if r != "/" and r.startswith(d.rstrip("/") + "/")})

    async def stat(self, r):
        self.n += 1
        if self.cut_after and self.n > self.cut_after:
            raise ConnectionResetError("cable")
        f = datetime(2026, 12, 30)
        if r in self.dirs:
            return {"st_ifmt": "S_IFDIR", "st_size": 64, "st_blocks": 0, "st_mtime": f}
        if r not in self.a:
            raise AfcFileNotFoundError("not there", 8)
        c = self.a[r]
        t = len(c) if isinstance(c, bytes) else c
        return {"st_ifmt": "S_IFREG", "st_size": t, "st_blocks": 0 if "icloud" in r else -(-t // 512), "st_mtime": f}

    async def walk(self, d):
        ns = await self.listdir(d)
        ds = [n for n in ns if posixpath.join(d, n) in self.dirs]
        yield d, ds, [n for n in ns if n not in ds]
        for x in ds:
            async for t in self.walk(posixpath.join(d, x)):
                yield t

    async def fopen(self, r):
        self.opened[r] = 0
        return r

    async def fread(self, r, n):
        p = self.opened[r]
        self.opened[r] = p + n
        return self.a[r][p : p + n]

    async def fclose(self, r):
        del self.opened[r]


def listing(col=13):
    v, g = "/private/var/", 10**9
    rows = [
        (v + "mobile/Media/DCIM/100APPLE/IMG_1.HEIC", 5 * g), (v + "mobile/Media/DCIM/100APPLE/IMG_2.MOV", 9 * g),
        (v + f"containers/Bundle/Application/{U[0]}/WhatsApp.app/x", g), (v + f"mobile/Containers/Data/Application/{U[1]}/Documents/chat.db", 7 * g),
        (v + "MobileAsset/voices", 6 * g), ("/System/Library/x", 12 * g),
    ]
    return ("Used:\t%d\n" % (45 * g) + "".join("\t".join([str(t), *["0"] * (col - 2), r]) + "\n" for r, t in rows)).encode()


class FakePhone(it.Phone):
    afc = FakeAfc({"/DCIM/100APPLE/IMG_%d.HEIC" % i: 3_000_000 + i * 9000 for i in range(900)} | {"/DCIM/100APPLE/V%d.MOV" % i: 90_000_000 * (i + 1) for i in range(12)} | {"/Books/book.pdf": 40_000_000})
    logs = FakeAfc({"/FilesystemMeta-2026-12-30.fsmeta/private_var_mobile-1.fslisting": listing(), "/FilesystemMeta-2026-12-30.fsmeta/README.txt": b"hello", "/other.ips": b"x"})

    async def watch(self):
        self.state, self.serial = "ready", "fake"
        self.info = {"name": "Fake iPhone", "model": "iPhone 15", "ios": "27.1", "total": 128 * 10**9, "free": 30 * 10**9}

    async def scan(self):
        files, skipped = await it.walk_media(self.afc, self.progress)
        apps = [{"id": "net.whatsapp.WhatsApp", "name": "WhatsApp", "app": 2 * 10**8, "data": 11 * 10**9}, {"id": "com.spotify.client", "name": "Spotify", "app": 18 * 10**7, "data": 4 * 10**9}]
        self.progress["result"] = {"device": self.info, "files": files, "skipped": skipped, "apps": apps}

    async def reports(self):
        n = "/FilesystemMeta-2026-12-30.fsmeta"
        return {"reports": [{"name": n, "size": len(listing()), "date": 1798640000}], "apps": {U[0]: "WhatsApp", U[1]: "WhatsApp"}, "device": self.info}

    @contextlib.asynccontextmanager
    async def _nothing(self):
        yield None

    async def connect(self, timeout=5):
        return self._nothing()


class FakeManager:
    def __init__(self, ld):
        self.afc = contextlib.nullcontext(FakePhone.logs)


if __name__ == "__main__":
    it.CrashReportsManager = FakeManager
    s = it.start(FakePhone())
    print(s.url, flush=True)
    s.serve_forever()
