# /// script
# requires-python = ">=3.10"
# dependencies = ["pymobiledevice3>=11.84,<12"]
# ///
"""Muestra qué ocupa el espacio de un iPhone conectado por cable. Solo lee: no borra ni cambia nada."""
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

PAGINA = Path(getattr(sys, "_MEIPASS", Path(__file__).parent)) / "web" / "index.html"
UUID = re.compile(r"[0-9A-F]{8}-(?:[0-9A-F]{4}-){3}[0-9A-F]{12}", re.I)
INVISIBLES = re.compile("[\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff]")
PARALELO = 24
TROZO = 1 << 20


async def recorrer(afc, avance):
    """Lista [ruta, bytes ocupados, tamaño exacto] de todo lo que iOS muestra por cable (/var/mobile/Media)."""
    cola, archivos, omitidos = asyncio.Queue(), [], 0
    cola.put_nowait("/")
    turno = asyncio.Semaphore(PARALELO)

    async def mirar(ruta):
        async with turno:
            try:
                return ruta, await afc.stat(ruta)
            except AfcException:
                return ruta, None

    async def obrero():
        nonlocal omitidos
        while True:
            carpeta = await cola.get()
            try:
                nombres = await afc.listdir(carpeta)
            except AfcException:
                nombres, omitidos = [], omitidos + 1
            for i in range(0, len(nombres), 200):
                for ruta, st in await asyncio.gather(*(mirar(posixpath.join(carpeta, n)) for n in nombres[i : i + 200])):
                    if st is None:
                        omitidos += 1
                    elif st["st_ifmt"] == "S_IFDIR":
                        cola.put_nowait(ruta)
                    elif st["st_ifmt"] == "S_IFREG":
                        # Bloques y no tamaño: una foto que solo está en iCloud no ocupa espacio aquí.
                        tam = st["st_blocks"] * 512
                        archivos.append([ruta, tam, st["st_size"]])
                        avance["files"] += 1
                        avance["bytes"] += tam
            cola.task_done()

    fin = asyncio.create_task(cola.join())
    obreros = [asyncio.create_task(obrero()) for _ in range(4)]
    try:
        listos, _ = await asyncio.wait([fin, *obreros], return_when=asyncio.FIRST_COMPLETED)
        if fin not in listos:
            listos.pop().result()  # un obrero solo termina si falló: por ejemplo, si se desconectó el cable
    finally:
        for t in [fin, *obreros]:
            t.cancel()
        await asyncio.gather(fin, *obreros, return_exceptions=True)
    return archivos, omitidos


def nombre_app(bundle, a):
    for clave in ("CFBundleDisplayName", "CFBundleName"):
        n = INVISIBLES.sub("", str(a.get(clave) or "")).strip()
        if n:
            return n
    return bundle


def carpetas_apps(apps):
    """UUID de cada carpeta de app -> nombre de la app, para ponerle nombre a las rutas del informe."""
    mapa = {}
    for bundle, a in apps.items():
        grupos = a.get("GroupContainers") or {}
        for ruta in [a.get("Path"), a.get("Container"), *(grupos.values() if isinstance(grupos, dict) else [])]:
            m = UUID.search(str(ruta or ""))
            if m:
                mapa.setdefault(m.group().upper(), nombre_app(bundle, a))
    return mapa


class Telefono:
    def __init__(self):
        self.estado, self.info, self.error, self.serie = "buscando", {}, None, None
        self.analisis = {"files": 0, "bytes": 0, "result": None, "error": None}
        self.tarea = None

    async def abrir(self, espera=5):
        return await create_using_usbmux(serial=self.serie, connection_type="USB", pair_timeout=espera)

    async def vigilar(self):
        while True:
            try:
                await self._revisar()
            except Exception as e:
                logging.debug("vigilar", exc_info=True)
                self.estado, self.error, self.serie = "error", f"{type(e).__name__}: {e}", None
            await asyncio.sleep(1.5)

    async def _revisar(self):
        try:
            series = [d.serial for d in await usbmux.list_devices() if d.is_usb]
        except ConnectionFailedToUsbmuxdError:
            # En Linux udev arranca usbmuxd recién al conectar un iPhone: si está instalado, lo que falta es el cable.
            falta_cable = sys.platform == "linux" and shutil.which("usbmuxd", path="/usr/bin:/usr/sbin:/usr/local/sbin:/sbin")
            self.estado, self.serie = "nada" if falta_cable else "servicio", None
            return
        if not series:
            self.estado, self.serie, self.error = "nada", None, None
            return
        if self.serie in series and self.estado in ("listo", "rechazado"):
            return
        self.serie, self.estado, self.error = series[0], "conectando", None
        aviso = asyncio.get_running_loop().call_later(2, lambda: setattr(self, "estado", "confiar"))
        try:
            ld = await self.abrir(espera=120)
        except (PasswordRequiredError, PasscodeRequiredError):
            self.estado = "bloqueado"
        except UserDeniedPairingError:
            self.estado = "rechazado"
        except PairingDialogResponsePendingError:
            self.estado = "confiar"
        else:
            async with ld:
                self.info = await self._ficha(ld)
            self.estado = "listo"
        finally:
            aviso.cancel()

    async def _ficha(self, ld):
        disco = await ld.get_value("com.apple.disk_usage") or {}
        async with AfcService(ld) as afc:
            fs = await afc.get_device_info()
        return {
            "name": await ld.get_value(key="DeviceName"),
            "model": getattr(ld, "display_name", None) or await ld.get_value(key="ProductType"),
            "ios": await ld.get_value(key="ProductVersion"),
            "total": int(disco.get("TotalDiskCapacity") or fs["FSTotalBytes"]),
            "free": int(fs["FSFreeBytes"]),
            "disk": {k: v for k, v in disco.items() if isinstance(v, int)},
        }

    async def analizar(self):
        a = self.analisis
        try:
            async with await self.abrir() as ld:
                self.info = await self._ficha(ld)
                async with InstallationProxyService(ld) as ip:
                    apps = await ip.get_apps(calculate_sizes=True)
                async with AfcService(ld) as afc:
                    archivos, omitidos = await recorrer(afc, a)
            a["result"] = {
                "device": self.info,
                "files": archivos,
                "skipped": omitidos,
                "apps": [
                    {"id": b, "name": nombre_app(b, x), "app": x.get("StaticDiskUsage") or 0, "data": x.get("DynamicDiskUsage") or 0}
                    for b, x in apps.items()
                ],
            }
        except Exception as e:
            logging.debug("analizar", exc_info=True)
            a["error"] = f"Se cortó el análisis. Revisa el cable, desbloquea el iPhone y prueba otra vez. ({type(e).__name__}: {e})"

    async def empezar(self):
        if not self.tarea or self.tarea.done():
            self.analisis = {"files": 0, "bytes": 0, "result": None, "error": None}
            self.tarea = asyncio.create_task(self.analizar())
        return self.analisis

    async def informes(self):
        async with await self.abrir() as ld:
            async with InstallationProxyService(ld) as ip:
                apps = await ip.get_apps()
            m = CrashReportsManager(ld)
            await m.flush()
            async with m.afc as afc:
                hallados = []
                for ruta in await m.ls("/", depth=2):
                    if not posixpath.basename(ruta).startswith("FilesystemMeta") or any(ruta.startswith(h["name"] + "/") for h in hallados):
                        continue
                    st = await afc.stat(ruta)
                    tam = st["st_size"]
                    if st["st_ifmt"] == "S_IFDIR":
                        tam = sum([(await afc.stat(posixpath.join(d, f)))["st_size"] async for d, _, fs in afc.walk(ruta) for f in fs])
                    hallados.append({"name": ruta, "size": tam, "date": st["st_mtime"].timestamp()})
        return {"reports": sorted(hallados, key=lambda h: -h["date"]), "apps": carpetas_apps(apps), "device": self.info}

    async def bajar(self, nombre):
        """Entrega el informe en trozos. Si iOS lo guardó como carpeta, lo empaqueta como .tar al vuelo."""
        async with await self.abrir() as ld, CrashReportsManager(ld).afc as afc:
            if (await afc.stat(nombre))["st_ifmt"] != "S_IFDIR":
                async for b in self._leer(afc, nombre):
                    yield b
                return
            async for d, _, fs in afc.walk(nombre):
                for f in fs:
                    ruta = posixpath.join(d, f)
                    t = tarfile.TarInfo(ruta.lstrip("/"))
                    t.size = (await afc.stat(ruta))["st_size"]
                    yield t.tobuf()
                    async for b in self._leer(afc, ruta, t.size):
                        yield b
                    yield bytes(-t.size % 512)
            yield bytes(1024)

    @staticmethod
    async def _leer(afc, ruta, tam=None):
        if tam is None:
            tam = (await afc.stat(ruta))["st_size"]
        h = await afc.fopen(ruta)
        try:
            while tam > 0:
                b = await afc.fread(h, min(TROZO, tam))
                if not b:
                    raise EOFError(f"{ruta} terminó antes de tiempo")
                tam -= len(b)
                yield b
        finally:
            await afc.fclose(h)


class Servidor(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, telefono, loop, puerto=0):
        super().__init__(("127.0.0.1", puerto), Pedido)
        self.telefono, self.loop, self.clave = telefono, loop, secrets.token_urlsafe(24)
        self.host = f"127.0.0.1:{self.server_address[1]}"
        self.url = f"http://{self.host}/?k={self.clave}"

    def correr(self, coro):
        return asyncio.run_coroutine_threadsafe(coro, self.loop).result()


class Pedido(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def enviar(self, codigo, cuerpo, tipo="application/json"):
        cuerpo = cuerpo if isinstance(cuerpo, bytes) else (cuerpo if isinstance(cuerpo, str) else json.dumps(cuerpo)).encode()
        self.send_response(codigo)
        self.send_header("Content-Type", tipo + "; charset=utf-8")
        self.send_header("Content-Length", str(len(cuerpo)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.end_headers()
        self.wfile.write(cuerpo)

    def permitido(self):
        # Otra página abierta en el navegador no puede leer el iPhone: hace falta la clave y el host exacto.
        if self.headers.get("Host") == self.server.host and secrets.compare_digest(self.headers.get("X-Clave") or "", self.server.clave):
            return True
        self.enviar(403, "Sin permiso", "text/plain")
        return False

    def do_GET(self):
        u, s = urlsplit(self.path), self.server
        if u.path == "/":
            return self.enviar(200, PAGINA.read_bytes(), "text/html")
        if not u.path.startswith("/api/"):
            return self.enviar(404, "No existe", "text/plain")
        if not self.permitido():
            return
        t = s.telefono
        try:
            if u.path == "/api/device":
                self.enviar(200, {"state": t.estado, "error": t.error, "info": t.info, "os": sys.platform})
            elif u.path == "/api/scan":
                self.enviar(200, t.analisis)
            elif u.path == "/api/reports":
                self.enviar(200, s.correr(t.informes()))
            elif u.path == "/api/report":
                self.transmitir(parse_qs(u.query).get("name", [""])[0])
            else:
                self.enviar(404, "No existe", "text/plain")
        except (BrokenPipeError, ConnectionResetError):
            pass
        except Exception as e:
            logging.debug("pedido", exc_info=True)
            self.enviar(500, f"No pude leer el iPhone. Desbloquéalo y prueba otra vez. ({type(e).__name__}: {e})", "text/plain")

    def do_POST(self):
        if not self.permitido():
            return
        if self.path != "/api/scan":
            return self.enviar(404, "No existe", "text/plain")
        self.enviar(200, self.server.correr(self.server.telefono.empezar()))

    def transmitir(self, nombre):
        cola, corte = queue.Queue(maxsize=8), threading.Event()

        async def productor():
            async def poner(x):
                while not corte.is_set():
                    try:
                        return cola.put_nowait(x)
                    except queue.Full:
                        await asyncio.sleep(0.01)
                raise asyncio.CancelledError

            try:
                async for b in self.server.telefono.bajar(nombre):
                    await poner(b)
                await poner(None)
            except Exception as e:
                await poner(e)

        asyncio.run_coroutine_threadsafe(productor(), self.server.loop)
        b = cola.get()
        if isinstance(b, Exception):
            raise b
        try:
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            while b is not None:
                if isinstance(b, Exception):
                    logging.error("Se cortó la copia del informe: %s", b)
                    return
                self.wfile.write(b)
                b = cola.get()
        finally:
            corte.set()


def iniciar(telefono, puerto=0):
    loop = asyncio.new_event_loop()
    threading.Thread(target=loop.run_forever, daemon=True).start()
    asyncio.run_coroutine_threadsafe(telefono.vigilar(), loop)
    return Servidor(telefono, loop, puerto)


def main():
    logging.basicConfig(level=logging.DEBUG if "--debug" in sys.argv else logging.CRITICAL)
    servidor = iniciar(Telefono())
    print(f"Abierto en {servidor.url}\nPara cerrar el programa: Ctrl+C", flush=True)
    if "--no-abrir" not in sys.argv:
        webbrowser.open(servidor.url)
    try:
        servidor.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
