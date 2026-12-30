"""La app de verdad con un motor que usa la RAM como el de Spotify: qué salta al tocar cada cosa y cuánto dura.

Se usa igual que `herramientas/medir.py`, con `--pasos saltos,bandeja`.
"""

import ctypes
import os
import statistics
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "herramientas"))
import medir as m  # noqa: E402

VUELTAS = 2
CADA = 0.1
QUE = f"{os.environ['LAB_VERSION']} {os.environ['LAB_MODELO']}"
w = m.w


def trabajado(p):
    """Milisegundos de procesador de ese proceso."""
    tiempos = [w.FILETIME() for _ in range(4)]
    m.k.GetProcessTimes(w.HANDLE(p), *map(ctypes.byref, tiempos))
    return sum((t.dwHighDateTime << 32) + t.dwLowDateTime for t in tiempos[2:]) / 1e4


class Mirar(threading.Thread):
    """Diez medidas por segundo: la hora y, de la app y del motor, MB privados, fallas y procesador."""

    def __init__(self):
        super().__init__(daemon=True)
        motor = [i for i, _, exe, _ in m.procesos() if "soloist" in exe.lower()]
        self.quien = [m.k.OpenProcess(0x1000 | 0x400 | 0x10, False, i) for i in (m.APP.pid, *motor)]
        self.visto = []
        self.sigue = True
        self.start()

    def run(self):
        toca = time.time()
        while self.sigue:
            fila = [time.time()]
            for p in self.quien[:2]:
                c = m.Contadores(cb=ctypes.sizeof(m.Contadores))
                m.ps.GetProcessMemoryInfo(p, ctypes.byref(c), c.cb)
                fila += [c.privada / m.MB, c.fallos, trabajado(p)]
            self.visto.append(fila)
            toca += CADA
            time.sleep(max(0, toca - time.time()))

    def en(self, desde, hasta, cual):
        return [f[cual] for f in self.visto if desde <= f[0] < hasta] or [float("nan")]

    def resumen(self, nombre, desde, hasta):
        for quien, cual in (("app", 1), ("motor", 4)):
            mb, ms = self.en(desde, hasta, cual), self.en(desde, hasta, cual + 2)
            print(
                f"## {QUE} | {nombre} | {quien}: promedio {statistics.mean(mb):.1f} MB, máximo {max(mb):.1f},"
                f" trabajó {ms[-1] - ms[0]:.0f} ms en {hasta - desde:.0f} s",
                flush=True,
            )
            serie = [max(self.en(desde + s, desde + s + 2, cual)) for s in range(0, int(hasta - desde), 2)]
            print(f"## {QUE} | {nombre} | serie {quien} cada 2 s: " + " ".join(f"{v:.1f}" for v in serie), flush=True)


ACCIONES = {
    "volumen": lambda: m.rueda(*m.BARRA, 1),
    "adelantar": lambda: m.clic(400, 616, 0),
    "otra canción": lambda: m.clic(*m.SIGUIENTE, 0),
}


def empezar():
    m.abrir(SONUS_RAM_CON_MUSICA=os.environ["LAB_MODELO"], LAB_SEGUIDO="1")
    m.preparar()
    m.doble(*m.cancion(3))
    m.u.SetCursorPos(5, 5)
    return Mirar()


def saltos():
    ojo = empezar()
    time.sleep(50)
    inicio = time.time()
    juntos = {}
    for vuelta in range(VUELTAS):
        for nombre, hacer in ACCIONES.items():
            t = time.time()
            hacer()
            time.sleep(max(0, t + 12 - time.time()))
            if vuelta == 0:
                m.foto(f"{QUE}-{nombre}".replace(" ", "-"), sin_tocar=True)
            time.sleep(max(0, t + 28 - time.time()))
            for quien, cual in (("app", 1), ("motor", 4)):
                antes = statistics.median(ojo.en(t - 3, t - 0.1, cual))
                despues = [max(ojo.en(t + s, t + s + 1, cual)) for s in range(28)]
                juntos.setdefault((nombre, quien), []).append([antes, *despues])
            # Otra canción, y a esperar que Sonus devuelva la memoria, para partir siempre desde lo mismo.
            m.clic(*m.SIGUIENTE, 0)
            time.sleep(45)
    for (nombre, quien), vueltas in juntos.items():
        medio = [statistics.mean(v) for v in zip(*vueltas)]
        print(f"## {QUE} | {nombre:12} | {quien:5} | antes {medio[0]:4.1f} | " + " ".join(f"{v:.1f}" for v in medio[1:]), flush=True)
    ojo.resumen("ventana", inicio, time.time())
    ojo.sigue = False
    m.cerrar()


def bandeja():
    """Cinco canciones que siguen solas con la ventana cerrada. El motor cuenta que cambió, sin detener la música."""
    m.abrir(SONUS_RAM_CON_MUSICA=os.environ["LAB_MODELO"], LAB_SEGUIDO="1")
    m.esperar(lambda: m.control("motor")["conectado"], 30, "el motor")
    time.sleep(3)
    m.doble(*m.cancion(3))
    ojo = Mirar()
    time.sleep(10)
    m.u.PostMessageW(m.ventana(), m.WM_CLOSE, 0, 0)
    m.esperar(lambda: not m.ventana(), motivo="que se cierre la ventana")
    time.sleep(40)
    inicio = time.time()
    for _ in range(5):
        m.control("orden?command=skip_next")
        time.sleep(60)
    ojo.resumen("bandeja", inicio, time.time())
    m.comprobar(m.control("motor")["estado"] == "playing", "la música sigue con la ventana cerrada")
    ojo.sigue = False
    m.cerrar()


m.PASOS |= {"saltos": saltos, "bandeja": bandeja}
m.main()
