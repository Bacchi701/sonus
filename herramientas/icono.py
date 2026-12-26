"""Arma recursos/chincol.ico con el dibujo de la app. Solo hace falta si cambia el pájaro.

    python herramientas/icono.py
"""

import io
import struct
import subprocess
from pathlib import Path

from PIL import Image

RAIZ = Path(__file__).resolve().parent.parent
LADOS = [16, 20, 24, 32, 40, 48, 64, 256]

imagenes = []
for lado in LADOS:
    orden = ["cargo", "run", "--quiet", "--example", "icono", "--", str(lado)]
    imagen = Image.frombytes("RGBA", (lado, lado), subprocess.run(orden, cwd=RAIZ, check=True, capture_output=True).stdout)
    if lado == 256:
        png = io.BytesIO()
        imagen.save(png, "PNG", optimize=True)
        imagenes.append((lado, png.getvalue()))
        continue
    # Los tamaños que carga la app van sin comprimir: así Windows no trae su lector de PNG a la memoria.
    cabecera = struct.pack("<IiiHHIIiiII", 40, lado, lado * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    mascara = bytes((lado + 31) // 32 * 4 * lado)
    imagenes.append((lado, cabecera + imagen.tobytes("raw", "BGRA", 0, -1) + mascara))

salida = struct.pack("<HHH", 0, 1, len(imagenes))
posicion = len(salida) + 16 * len(imagenes)
for lado, datos in imagenes:
    salida += struct.pack("<BBBBHHII", lado % 256, lado % 256, 0, 0, 1, 32, len(datos), posicion)
    posicion += len(datos)
(RAIZ / "recursos" / "chincol.ico").write_bytes(salida + b"".join(datos for _, datos in imagenes))
print(posicion, "bytes")
