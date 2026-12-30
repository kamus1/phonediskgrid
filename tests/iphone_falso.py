"""iPhone simulado para probar el programa sin cable. Uso: python tests/iphone_falso.py"""
import contextlib
import posixpath
import sys
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
import iphone_treesize as it
from pymobiledevice3.exceptions import AfcException, AfcFileNotFoundError

U = ["AAAAAAAA-1111-2222-3333-444444444444", "BBBBBBBB-1111-2222-3333-444444444444"]


class AfcFalso:
    def __init__(self, archivos, prohibidas=(), corte=None):
        self.a, self.prohibidas, self.corte, self.n, self.abiertos = archivos, set(prohibidas), corte, 0, {}
        self.dirs = {"/"}
        for r in archivos:
            while (r := posixpath.dirname(r)) != "/":
                self.dirs.add(r)

    async def listdir(self, d):
        if d in self.prohibidas:
            raise AfcException("sin permiso", 10)
        return sorted({r[len(d.rstrip("/")) + 1 :].split("/")[0] for r in [*self.a, *self.dirs] if r != "/" and r.startswith(d.rstrip("/") + "/")})

    async def stat(self, r):
        self.n += 1
        if self.corte and self.n > self.corte:
            raise ConnectionResetError("cable")
        f = datetime(2026, 12, 30)
        if r in self.dirs:
            return {"st_ifmt": "S_IFDIR", "st_size": 64, "st_blocks": 0, "st_mtime": f}
        if r not in self.a:
            raise AfcFileNotFoundError("no está", 8)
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
        self.abiertos[r] = 0
        return r

    async def fread(self, r, n):
        p = self.abiertos[r]
        self.abiertos[r] = p + n
        return self.a[r][p : p + n]

    async def fclose(self, r):
        del self.abiertos[r]


def listado(col=13):
    v, g = "/private/var/", 10**9
    filas = [
        (v + "mobile/Media/DCIM/100APPLE/IMG_1.HEIC", 5 * g), (v + "mobile/Media/DCIM/100APPLE/IMG_2.MOV", 9 * g),
        (v + f"containers/Bundle/Application/{U[0]}/WhatsApp.app/x", g), (v + f"mobile/Containers/Data/Application/{U[1]}/Documents/chat.db", 7 * g),
        (v + "MobileAsset/voces", 6 * g), ("/System/Library/x", 12 * g),
    ]
    return ("Used:\t%d\n" % (45 * g) + "".join("\t".join([str(t), *["0"] * (col - 2), r]) + "\n" for r, t in filas)).encode()


class TelefonoFalso(it.Telefono):
    afc = AfcFalso({"/DCIM/100APPLE/IMG_%d.HEIC" % i: 3_000_000 + i * 9000 for i in range(900)} | {"/DCIM/100APPLE/V%d.MOV" % i: 90_000_000 * (i + 1) for i in range(12)} | {"/Books/libro.pdf": 40_000_000})
    registros = AfcFalso({"/FilesystemMeta-2026-12-30.fsmeta/private_var_mobile-1.fslisting": listado(), "/FilesystemMeta-2026-12-30.fsmeta/README.txt": b"hola", "/otro.ips": b"x"})

    async def vigilar(self):
        self.estado, self.serie = "listo", "falso"
        self.info = {"name": "iPhone falso", "model": "iPhone 15", "ios": "27.1", "total": 128 * 10**9, "free": 30 * 10**9}

    async def analizar(self):
        archivos, omitidos = await it.recorrer(self.afc, self.analisis)
        apps = [{"id": "net.whatsapp.WhatsApp", "name": "WhatsApp", "app": 2 * 10**8, "data": 11 * 10**9}, {"id": "com.spotify.client", "name": "Spotify", "app": 18 * 10**7, "data": 4 * 10**9}]
        self.analisis["result"] = {"device": self.info, "files": archivos, "skipped": omitidos, "apps": apps}

    async def informes(self):
        n = "/FilesystemMeta-2026-12-30.fsmeta"
        return {"reports": [{"name": n, "size": len(listado()), "date": 1798640000}], "apps": {U[0]: "WhatsApp", U[1]: "WhatsApp"}, "device": self.info}

    @contextlib.asynccontextmanager
    async def _nada(self):
        yield None

    async def abrir(self, espera=5):
        return self._nada()


class GestorFalso:
    def __init__(self, ld):
        self.afc = contextlib.nullcontext(TelefonoFalso.registros)


if __name__ == "__main__":
    it.CrashReportsManager = GestorFalso
    s = it.iniciar(TelefonoFalso())
    print(s.url, flush=True)
    s.serve_forever()
