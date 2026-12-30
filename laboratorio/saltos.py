"""Prueba 1: la app de verdad con un motor que usa la RAM como el de Spotify. Qué salta al tocar cada cosa, y de quién es.

Se usa igual que `herramientas/medir.py`, con `--pasos saltos`.
"""

import ctypes
import json
import os
import statistics
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "herramientas"))
import medir as m  # noqa: E402

VUELTAS = 3
CADA = 0.1


class Mirar(threading.Thread):
    """Diez medidas por segundo de la app y del motor: segundo, MB privados de cada uno y fallas de cada uno."""

    def __init__(self):
        super().__init__(daemon=True)
        motor = [i for i, padre, exe, _ in m.procesos() if "soloist" in exe.lower()]
        self.quien = [m.k.OpenProcess(0x1000 | 0x400 | 0x10, False, i) for i in (m.APP.pid, *motor)]
        self.visto = []
        self.start()

    def run(self):
        toca = time.time()
        while True:
            fila = [time.time()]
            for p in self.quien[:2]:
                c = m.Contadores(cb=ctypes.sizeof(m.Contadores))
                m.ps.GetProcessMemoryInfo(p, ctypes.byref(c), c.cb)
                fila += [c.privada / m.MB, c.fallos]
            self.visto.append(fila)
            toca += CADA
            time.sleep(max(0, toca - time.time()))

    def en(self, desde, hasta, cual):
        return [f[cual] for f in self.visto if desde <= f[0] < hasta] or [float("nan")]


def puntero():
    """El puntero de verdad cruza la ventana, sin apretar nada."""
    for i in range(20):
        p = m.w.POINT(500 + 5 * i, 200 + 15 * i)
        m.u.ClientToScreen(m.ventana(), ctypes.byref(p))
        m.u.SetCursorPos(p.x, p.y)
        time.sleep(0.03)
    m.u.SetCursorPos(5, 5)


ACCIONES = {
    "mover el puntero": puntero,
    "volumen, un paso": lambda: m.rueda(*m.BARRA, 1),
    "volumen, seis pasos": lambda: m.rueda(*m.BARRA, -6, 0.1),
    "adelantar": lambda: m.clic(400, 616, 0),
    "otra canción": lambda: m.clic(*m.SIGUIENTE, 0),
}


def saltos():
    modelo = os.environ["LAB_MODELO"]
    m.abrir(SONUS_RAM_CON_MUSICA=modelo)
    m.preparar()
    m.doble(*m.cancion(3))
    m.u.SetCursorPos(5, 5)
    ojo = Mirar()
    inicio = time.time()
    time.sleep(50)
    resultados = {}
    for vuelta in range(VUELTAS):
        for nombre, hacer in ACCIONES.items():
            t = time.time()
            uso = m.procesador()
            hacer()
            if vuelta == 0:
                time.sleep(max(0, t + 5.5 - time.time()))
                m.foto(f"{modelo}-{nombre.replace(' ', '-').replace(',', '')}", sin_tocar=True)
            time.sleep(max(0, t + 28 - time.time()))
            datos = {"ms de la app": m.procesador() - uso}
            for quien, cual in (("app", 1), ("motor", 3)):
                antes = statistics.median(ojo.en(t - 3, t - 0.1, cual))
                datos[quien] = [
                    antes,
                    max(ojo.en(t, t + 4, cual)),
                    statistics.median(ojo.en(t + 9, t + 11, cual)),
                    statistics.median(ojo.en(t + 26, t + 28, cual)),
                    ojo.en(t + 4, t + 5, cual + 1)[0] - ojo.en(t - 0.3, t, cual + 1)[0],
                ]
            resultados.setdefault(nombre, []).append(datos)
            a, b = datos["app"], datos["motor"]
            print(
                f"## {modelo} | {nombre:20} | app {a[0]:4.1f} salta a {a[1]:4.1f}, 10 s {a[2]:4.1f}, 27 s {a[3]:4.1f}, fallas {a[4]:5}"
                f" | motor {b[0]:4.1f} salta a {b[1]:4.1f}, 10 s {b[2]:4.1f}, 27 s {b[3]:4.1f}, fallas {b[4]:5}"
                f" | total {a[0] + b[0]:4.1f} a {a[1] + b[1]:4.1f} | la app trabajó {datos['ms de la app']:.0f} ms",
                flush=True,
            )
            # Otra canción, y a esperar que Sonus devuelva la memoria, para partir siempre desde lo mismo.
            m.clic(*m.SIGUIENTE, 0)
            time.sleep(45)
    final = time.time()
    for quien, cual in (("app", 1), ("motor", 3)):
        serie = [max(ojo.en(inicio + s, inicio + s + 2, cual)) for s in range(0, int(final - inicio), 2)]
        print(f"## {modelo} serie {quien} cada 2 s: " + " ".join(f"{v:.1f}" for v in serie), flush=True)
    m.RESULTADOS["saltos"] = resultados
    m.cerrar()


m.PASOS["saltos"] = saltos
m.main()
