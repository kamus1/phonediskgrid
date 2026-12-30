# Espacio del iPhone

Muestra en cuadrados de colores qué ocupa el espacio de un iPhone. Solo lee: no borra ni cambia nada, y los datos no salen de tu equipo.

## Usarlo

**Con cable (Linux, Windows y Mac):** instala [uv](https://docs.astral.sh/uv/getting-started/installation/) y, en esta carpeta, corre:

    uv run iphone_treesize.py

Se abre en el navegador. Conecta el iPhone, desbloquéalo y toca "Confiar". Para cerrar el programa: Ctrl+C.

| Sistema | Qué más hace falta |
|---|---|
| Linux | `usbmuxd` (Arch: `sudo pacman -S usbmuxd`) |
| Windows | "Dispositivos Apple" de Microsoft Store, o iTunes |
| Mac | Nada |

**Sin instalar nada:** abre `web/index.html` y arrastra el informe de Apple. Ahí mismo están los pasos para crearlo.

## Qué muestra cada modo

- **Analizar por cable:** fotos y videos uno por uno, y el total de cada app. El sistema sale como un solo bloque, porque iOS no deja ver más.
- **Informe completo:** todos los archivos del informe "Disk Space Diagnostics" de Apple, incluidos los de "Datos del sistema".

## Tests

    node --test tests/core.test.mjs
    uv run --with pytest --with "pymobiledevice3>=11.84,<12" pytest -q tests

`tests/iphone_falso.py` levanta el programa con un iPhone simulado.
