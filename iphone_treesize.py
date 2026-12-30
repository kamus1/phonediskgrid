# /// script
# requires-python = ">=3.10"
# dependencies = ["pymobiledevice3>=11.84,<12"]
# ///
"""Shows what takes up the storage of an iPhone plugged in with a cable. It only reads: nothing is deleted or changed."""
import asyncio
import json
import logging
import posixpath
import queue
import re
import secrets
import shutil
import sys
import tarfile
import threading
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from pymobiledevice3 import usbmux
from pymobiledevice3.exceptions import (
    AfcException,
    ConnectionFailedToUsbmuxdError,
    PairingDialogResponsePendingError,
    PasscodeRequiredError,
    PasswordRequiredError,
    UserDeniedPairingError,
)
from pymobiledevice3.lockdown import create_using_usbmux
from pymobiledevice3.services.afc import AfcService
from pymobiledevice3.services.crash_reports import CrashReportsManager
from pymobiledevice3.services.installation_proxy import InstallationProxyService

PAGE = Path(getattr(sys, "_MEIPASS", Path(__file__).parent)) / "web" / "index.html"
UUID = re.compile(r"[0-9A-F]{8}-(?:[0-9A-F]{4}-){3}[0-9A-F]{12}", re.I)
INVISIBLE = re.compile("[\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff]")
PARALLEL = 24
CHUNK = 1 << 20


async def walk_media(afc, counts):
    """Lists [path, bytes on disk, exact size] of everything iOS shows over the cable (/var/mobile/Media)."""
    pending, files, skipped = asyncio.Queue(), [], 0
    pending.put_nowait("/")
    slots = asyncio.Semaphore(PARALLEL)

    async def look(path):
        async with slots:
            try:
                return path, await afc.stat(path)
            except AfcException:
                return path, None

    async def worker():
        nonlocal skipped
        while True:
            folder = await pending.get()
            try:
                names = await afc.listdir(folder)
            except AfcException:
                names, skipped = [], skipped + 1
            for i in range(0, len(names), 200):
                for path, st in await asyncio.gather(*(look(posixpath.join(folder, n)) for n in names[i : i + 200])):
                    if st is None:
                        skipped += 1
                    elif st["st_ifmt"] == "S_IFDIR":
                        pending.put_nowait(path)
                    elif st["st_ifmt"] == "S_IFREG":
                        # Blocks, not size: a photo that is only in iCloud takes no space here.
                        size = st["st_blocks"] * 512
                        files.append([path, size, st["st_size"]])
                        counts["files"] += 1
                        counts["bytes"] += size
            pending.task_done()

    done = asyncio.create_task(pending.join())
    workers = [asyncio.create_task(worker()) for _ in range(4)]
    try:
        finished, _ = await asyncio.wait([done, *workers], return_when=asyncio.FIRST_COMPLETED)
        if done not in finished:
            finished.pop().result()  # a worker only ends if it failed: for example, when the cable was pulled out
    finally:
        for t in [done, *workers]:
            t.cancel()
        await asyncio.gather(done, *workers, return_exceptions=True)
    return files, skipped


def app_name(bundle, a):
    for key in ("CFBundleDisplayName", "CFBundleName"):
        n = INVISIBLE.sub("", str(a.get(key) or "")).strip()
        if n:
            return n
    return bundle


def app_folders(apps):
    """UUID of each app folder -> name of the app, to name the paths in the report."""
    folders = {}
    for bundle, a in apps.items():
        groups = a.get("GroupContainers") or {}
        for path in [a.get("Path"), a.get("Container"), *(groups.values() if isinstance(groups, dict) else [])]:
            m = UUID.search(str(path or ""))
            if m:
                folders.setdefault(m.group().upper(), app_name(bundle, a))
    return folders


class Phone:
    def __init__(self):
        self.state, self.info, self.error, self.serial = "searching", {}, None, None
        self.progress = {"files": 0, "bytes": 0, "result": None, "error": None}
        self.task = None

    async def connect(self, timeout=5):
        return await create_using_usbmux(serial=self.serial, connection_type="USB", pair_timeout=timeout)

    async def watch(self):
        while True:
            try:
                await self._check()
            except Exception as e:
                logging.debug("watch", exc_info=True)
                self.state, self.error, self.serial = "error", f"{type(e).__name__}: {e}", None
            await asyncio.sleep(1.5)

    async def _check(self):
        try:
            serials = [d.serial for d in await usbmux.list_devices() if d.is_usb]
        except ConnectionFailedToUsbmuxdError:
            # On Linux, udev starts usbmuxd only when an iPhone is plugged in: if it is installed, what is missing is the cable.
            cable_missing = sys.platform == "linux" and shutil.which("usbmuxd", path="/usr/bin:/usr/sbin:/usr/local/sbin:/sbin")
            self.state, self.serial = "none" if cable_missing else "no_service", None
            return
        if not serials:
            self.state, self.serial, self.error = "none", None, None
            return
        if self.serial in serials and self.state in ("ready", "denied"):
            return
        self.serial, self.state, self.error = serials[0], "connecting", None
        reminder = asyncio.get_running_loop().call_later(2, lambda: setattr(self, "state", "trust"))
        try:
            ld = await self.connect(timeout=120)
        except (PasswordRequiredError, PasscodeRequiredError):
            self.state = "locked"
        except UserDeniedPairingError:
            self.state = "denied"
        except PairingDialogResponsePendingError:
            self.state = "trust"
        else:
            async with ld:
                self.info = await self._details(ld)
            self.state = "ready"
        finally:
            reminder.cancel()

    async def _details(self, ld):
        disk = await ld.get_value("com.apple.disk_usage") or {}
        async with AfcService(ld) as afc:
            fs = await afc.get_device_info()
        return {
            "name": await ld.get_value(key="DeviceName"),
            "model": getattr(ld, "display_name", None) or await ld.get_value(key="ProductType"),
            "ios": await ld.get_value(key="ProductVersion"),
            "total": int(disk.get("TotalDiskCapacity") or fs["FSTotalBytes"]),
            "free": int(fs["FSFreeBytes"]),
            "disk": {k: v for k, v in disk.items() if isinstance(v, int)},
        }

    async def scan(self):
        a = self.progress
        try:
            async with await self.connect() as ld:
                self.info = await self._details(ld)
                async with InstallationProxyService(ld) as ip:
                    apps = await ip.get_apps(calculate_sizes=True)
                async with AfcService(ld) as afc:
                    files, skipped = await walk_media(afc, a)
            a["result"] = {
                "device": self.info,
                "files": files,
                "skipped": skipped,
                "apps": [
                    {"id": b, "name": app_name(b, x), "app": x.get("StaticDiskUsage") or 0, "data": x.get("DynamicDiskUsage") or 0}
                    for b, x in apps.items()
                ],
            }
        except Exception as e:
            logging.debug("scan", exc_info=True)
            a["error"] = f"The scan was cut off. Check the cable, unlock the iPhone and try again. ({type(e).__name__}: {e})"

    async def start_scan(self):
        if not self.task or self.task.done():
            self.progress = {"files": 0, "bytes": 0, "result": None, "error": None}
            self.task = asyncio.create_task(self.scan())
        return self.progress

    async def reports(self):
        async with await self.connect() as ld:
            async with InstallationProxyService(ld) as ip:
                apps = await ip.get_apps()
            m = CrashReportsManager(ld)
            await m.flush()
            async with m.afc as afc:
                found = []
                for path in await m.ls("/", depth=2):
                    if not posixpath.basename(path).startswith("FilesystemMeta") or any(path.startswith(h["name"] + "/") for h in found):
                        continue
                    st = await afc.stat(path)
                    size = st["st_size"]
                    if st["st_ifmt"] == "S_IFDIR":
                        size = sum([(await afc.stat(posixpath.join(d, f)))["st_size"] async for d, _, fs in afc.walk(path) for f in fs])
                    found.append({"name": path, "size": size, "date": st["st_mtime"].timestamp()})
        return {"reports": sorted(found, key=lambda h: -h["date"]), "apps": app_folders(apps), "device": self.info}

    async def download(self, name):
        """Yields the report in chunks. If iOS stored it as a folder, it is packed as a .tar on the fly."""
        async with await self.connect() as ld, CrashReportsManager(ld).afc as afc:
            if (await afc.stat(name))["st_ifmt"] != "S_IFDIR":
                async for b in self._read(afc, name):
                    yield b
                return
            async for d, _, fs in afc.walk(name):
                for f in fs:
                    path = posixpath.join(d, f)
                    t = tarfile.TarInfo(path.lstrip("/"))
                    t.size = (await afc.stat(path))["st_size"]
                    yield t.tobuf()
                    async for b in self._read(afc, path, t.size):
                        yield b
                    yield bytes(-t.size % 512)
            yield bytes(1024)

    @staticmethod
    async def _read(afc, path, size=None):
        if size is None:
            size = (await afc.stat(path))["st_size"]
        h = await afc.fopen(path)
        try:
            while size > 0:
                b = await afc.fread(h, min(CHUNK, size))
                if not b:
                    raise EOFError(f"{path} ended too early")
                size -= len(b)
                yield b
        finally:
            await afc.fclose(h)


class Server(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, phone, loop, port=0):
        super().__init__(("127.0.0.1", port), Request)
        self.phone, self.loop, self.key = phone, loop, secrets.token_urlsafe(24)
        self.host = f"127.0.0.1:{self.server_address[1]}"
        self.url = f"http://{self.host}/?k={self.key}"

    def run(self, coro):
        return asyncio.run_coroutine_threadsafe(coro, self.loop).result()


class Request(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def reply(self, code, body, content_type="application/json"):
        body = body if isinstance(body, bytes) else (body if isinstance(body, str) else json.dumps(body)).encode()
        self.send_response(code)
        self.send_header("Content-Type", content_type + "; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.end_headers()
        self.wfile.write(body)

    def allowed(self):
        # Another page open in the browser cannot read the iPhone: it takes the key and the exact host.
        if self.headers.get("Host") == self.server.host and secrets.compare_digest(self.headers.get("X-Key") or "", self.server.key):
            return True
        self.reply(403, "Not allowed", "text/plain")
        return False

    def do_GET(self):
        u, s = urlsplit(self.path), self.server
        if u.path == "/":
            return self.reply(200, PAGE.read_bytes(), "text/html")
        if not u.path.startswith("/api/"):
            return self.reply(404, "Not found", "text/plain")
        if not self.allowed():
            return
        t = s.phone
        try:
            if u.path == "/api/device":
                self.reply(200, {"state": t.state, "error": t.error, "info": t.info, "os": sys.platform})
            elif u.path == "/api/scan":
                self.reply(200, t.progress)
            elif u.path == "/api/reports":
                self.reply(200, s.run(t.reports()))
            elif u.path == "/api/report":
                self.stream(parse_qs(u.query).get("name", [""])[0])
            else:
                self.reply(404, "Not found", "text/plain")
        except (BrokenPipeError, ConnectionResetError):
            pass
        except Exception as e:
            logging.debug("request", exc_info=True)
            self.reply(500, f"Could not read the iPhone. Unlock it and try again. ({type(e).__name__}: {e})", "text/plain")

    def do_POST(self):
        if not self.allowed():
            return
        if self.path != "/api/scan":
            return self.reply(404, "Not found", "text/plain")
        self.reply(200, self.server.run(self.server.phone.start_scan()))

    def stream(self, name):
        pending, stopped = queue.Queue(maxsize=8), threading.Event()

        async def producer():
            async def put(x):
                while not stopped.is_set():
                    try:
                        return pending.put_nowait(x)
                    except queue.Full:
                        await asyncio.sleep(0.01)
                raise asyncio.CancelledError

            try:
                async for b in self.server.phone.download(name):
                    await put(b)
                await put(None)
            except Exception as e:
                await put(e)

        # Kept in a variable: asyncio does not hold its tasks, and the garbage collector could end the copy halfway.
        task = asyncio.run_coroutine_threadsafe(producer(), self.server.loop)
        b = pending.get()
        if isinstance(b, Exception):
            raise b
        try:
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            while b is not None:
                if isinstance(b, Exception):
                    logging.error("The copy of the report was cut off: %s", b)
                    return
                self.wfile.write(b)
                b = pending.get()
        finally:
            stopped.set()
            del task


def start(phone, port=0):
    loop = asyncio.new_event_loop()
    threading.Thread(target=loop.run_forever, daemon=True).start()
    server = Server(phone, loop, port)
    server.watcher = asyncio.run_coroutine_threadsafe(phone.watch(), loop)  # kept for the same reason as in stream()
    return server


def main():
    logging.basicConfig(level=logging.DEBUG if "--debug" in sys.argv else logging.CRITICAL)
    server = start(Phone())
    print(f"Open at {server.url}\nTo close the program: Ctrl+C", flush=True)
    if "--no-open" not in sys.argv:
        webbrowser.open(server.url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
