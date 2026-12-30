import asyncio
import io
import json
import tarfile
import threading
import time
import urllib.error
import urllib.request

import pytest
from iphone_falso import AfcFalso, GestorFalso, TelefonoFalso, U, it, listado


def avance():
    return {"files": 0, "bytes": 0}


def test_recorre_todo_y_no_cuenta_lo_que_esta_solo_en_icloud():
    afc = AfcFalso({"/DCIM/100APPLE/a.heic": 1024, "/DCIM/100APPLE/icloud.heic": 9000, "/x.bin": 512, "/Priv/z": 5}, prohibidas=["/Priv"])
    a = avance()
    archivos, omitidos = asyncio.run(it.recorrer(afc, a))
    assert sorted(archivos) == [["/DCIM/100APPLE/a.heic", 1024, 1024], ["/DCIM/100APPLE/icloud.heic", 0, 9000], ["/x.bin", 512, 512]]
    assert omitidos == 1 and a == {"files": 3, "bytes": 1536}


def test_si_se_corta_el_cable_falla_en_vez_de_colgarse():
    afc = AfcFalso({f"/d{i}/f{j}": 10 for i in range(20) for j in range(20)}, corte=50)
    with pytest.raises(ConnectionResetError):
        asyncio.run(asyncio.wait_for(it.recorrer(afc, avance()), 5))


def test_carpetas_de_apps():
    apps = {"net.w": {"CFBundleDisplayName": "\u200eW", "Path": f"/private/var/containers/Bundle/Application/{U[0]}/W.app", "GroupContainers": {"g": f"/x/{U[1].lower()}"}}, "sin": {}}
    assert it.carpetas_apps(apps) == {U[0]: "W", U[1]: "W"}


@pytest.fixture
def servidor(monkeypatch):
    monkeypatch.setattr(it, "CrashReportsManager", GestorFalso)
    s = it.iniciar(TelefonoFalso())
    threading.Thread(target=s.serve_forever, daemon=True).start()
    yield s
    s.shutdown()


def pide(s, ruta, metodo="GET", **cab):
    r = urllib.request.Request(f"http://{s.host}{ruta}", method=metodo, headers={"X-Clave": s.clave, **cab})
    return urllib.request.urlopen(r, timeout=10).read()


@pytest.mark.parametrize("cab", [{"X-Clave": "mala"}, {"X-Clave": ""}, {"Host": "malo.com"}])
def test_sin_clave_o_desde_otro_host_no_entrega_nada(servidor, cab):
    for metodo, ruta in [("GET", "/api/device"), ("GET", "/api/reports"), ("GET", "/api/report?name=/x"), ("POST", "/api/scan")]:
        with pytest.raises(urllib.error.HTTPError) as e:
            pide(servidor, ruta, metodo, **cab)
        assert e.value.code == 403


def test_analisis_completo(servidor):
    pide(servidor, "/api/scan", "POST")
    for _ in range(100):
        d = json.loads(pide(servidor, "/api/scan"))
        if d["result"]:
            break
        time.sleep(0.05)
    assert len(d["result"]["files"]) == 913 and d["error"] is None


def test_baja_el_informe_guardado_como_carpeta(servidor):
    t = tarfile.open(fileobj=io.BytesIO(pide(servidor, "/api/report?name=/FilesystemMeta-2026-12-30.fsmeta")))
    n = "FilesystemMeta-2026-12-30.fsmeta/private_var_mobile-1.fslisting"
    assert t.extractfile(n).read() == listado()
    assert pide(servidor, "/api/report?name=/otro.ips") == b"x"


def test_informe_que_no_existe_da_error_claro(servidor):
    with pytest.raises(urllib.error.HTTPError) as e:
        pide(servidor, "/api/report?name=/nada")
    assert e.value.code == 500 and "iPhone" in e.value.read().decode()


@pytest.mark.parametrize("sistema, instalado, estado", [("linux", None, "servicio"), ("linux", "/usr/bin/usbmuxd", "nada"), ("win32", None, "servicio")])
def test_sin_usbmuxd_avisa(monkeypatch, sistema, instalado, estado):
    monkeypatch.setattr(it.sys, "platform", sistema)
    monkeypatch.setattr(it.shutil, "which", lambda *a, **k: instalado)
    async def falla():
        raise it.ConnectionFailedToUsbmuxdError()
    monkeypatch.setattr(it.usbmux, "list_devices", falla)
    t = it.Telefono()

    async def corre():
        await t._revisar()
    with asyncio.Runner() as r:
        r.run(corre())
    assert t.estado == estado
