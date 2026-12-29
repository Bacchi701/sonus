"""Mide qué ocupa Sonus en Linux mientras suena la música, y cuánto de eso quedó comprimido.

    python3 herramientas/medir-sonando.py [segundos]

Va con Sonus abierto y una canción sonando. Muestra solo cantidades: ni canciones ni nada de la cuenta. Solo lee: no cambia
nada en Sonus ni en el equipo.
"""

import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

CADA = 5
MONTON = 64 << 20
"""Los montones que la biblioteca de C le da a cada hilo parten en un múltiplo de esto."""


def leer(ruta):
    try:
        return Path(ruta).read_text()
    except OSError:
        return ""


def buscar():
    """La app, el motor y el proceso que avisa si el motor se cae."""
    hallados = {}
    for carpeta in Path("/proc").iterdir():
        if not carpeta.name.isdigit() or carpeta.stat().st_uid != os.getuid():
            continue
        nombre = leer(carpeta / "comm").strip().lower()
        if nombre == "soloist" and "crashpad" in leer(carpeta / "cmdline"):
            nombre = "avisos"
        if nombre in ("sonus", "soloist", "avisos"):
            hallados[nombre] = int(carpeta.name)
    return hallados


def medir(proceso):
    """Datos, programa, imágenes y lo que quedó aparte, en MB."""
    valores = dict(re.findall(r"^(\w+): +(\d+) kB", leer(f"/proc/{proceso}/smaps_rollup"), re.M))
    return [int(valores.get(c, 0)) / 1024 for c in ("Pss_Anon", "Pss_File", "Pss_Shmem", "SwapPss")]


def tipos(proceso):
    """Los datos de un proceso según de dónde salieron, estén en la RAM o aparte: por cada tipo, lo que mide cada zona."""
    zonas, tipo, guardia = {}, None, 0
    for linea in leer(f"/proc/{proceso}/smaps").splitlines():
        if zona := re.match(r"([0-9a-f]+)-([0-9a-f]+) (\S+) \S+ \S+ \d+ *(.*)", linea):
            desde, hasta = int(zona[1], 16), int(zona[2], 16)
            if zona[3].startswith("---"):
                tipo, guardia = None, hasta if hasta - desde <= 1 << 16 else 0
                continue
            if zona[4] == "[heap]":
                tipo = "montón principal"
            elif zona[4].startswith("/"):
                tipo = "del programa"
            elif desde % MONTON == 0:
                tipo = "montones de los hilos"
            elif desde == guardia or zona[4] == "[stack]":
                tipo = "pilas"
            else:
                tipo = "bloques sueltos"
            zonas.setdefault(tipo, []).append(0)
        elif tipo and (valor := re.match(r"(Anonymous|Swap): +(\d+) kB", linea)):
            zonas[tipo][-1] += int(valor[2]) / 1024
    return {t: sorted((mb for mb in z if mb >= 0.05), reverse=True) for t, z in zonas.items()}


def cancion():
    """Algo que cambia con la canción. No dice cuál es."""
    try:
        orden = "busctl --user --json=short get-property org.mpris.MediaPlayer2.sonus /org/mpris/MediaPlayer2"
        orden = [*orden.split(), "org.mpris.MediaPlayer2.Player", "Metadata"]
        return json.loads(subprocess.run(orden, capture_output=True, text=True, timeout=2).stdout)["data"]["mpris:trackid"]["data"]
    except (OSError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired):
        return None


def zram():
    """Donde el sistema guarda comprimido lo que saca de la RAM, si es que lo tiene."""
    for linea in leer("/proc/swaps").splitlines()[1:]:
        if linea.startswith("/dev/zram"):
            return Path("/sys/block", Path(linea.split()[0]).name)


def guardado():
    """Lo que hay guardado comprimido, lo que mide comprimido y lo que ocupa en total, en MB."""
    lugar = zram()
    numeros = leer(lugar / "mm_stat").split() if lugar else []
    return [int(n) / (1 << 20) for n in numeros[:3]] or [0, 0, 0]


def trabajo(procesos):
    """Segundos de procesador que ha usado cada uno, y las veces que tuvo que ir a buscar algo que no tenía en la RAM."""
    hecho = {}
    for nombre, proceso in procesos.items():
        partes = leer(f"/proc/{proceso}/stat").rpartition(")")[2].split() or ["0"] * 13
        hecho[nombre] = (int(partes[11]) + int(partes[12])) / os.sysconf("SC_CLK_TCK"), int(partes[9])
    return hecho


def equipo():
    ram = int(re.search(r"\d+", leer("/proc/meminfo") or "0")[0]) / (1 << 20)
    cambios = " ".join(leer(f"/sys/kernel/mm/{c}").strip() for c in ("lru_gen/enabled", "transparent_hugepage/enabled"))
    print(f"núcleo {os.uname().release}, {ram:.0f} GB, {os.cpu_count()} hilos, swappiness {leer('/proc/sys/vm/swappiness').strip()}, {cambios}")
    if lugar := zram():
        algoritmo = re.search(r"\[(.*?)\]", leer(lugar / "comp_algorithm") or "[?]")[1]
        print(f"zram {algoritmo} de {int(leer(lugar / 'disksize')) >> 30} GB")
    else:
        print("sin zram:", leer("/proc/swaps").replace("\n", " | "))


def en_la_ram(medidas):
    return sum(sum(m[:3]) for m in medidas.values())


def mirar(procesos, segundos):
    """Una medida por segundo. Muestra la más alta de cada tramo, y devuelve todos los totales."""
    print(f"\nCambia de canción cada medio minuto. Termina solo, en {segundos} segundos.")
    print("  s  total   motor: datos programa  avisos  Sonus  aparte")
    totales, suena, inicio = [], cancion(), time.time()
    for tramo in range(CADA, segundos + 1, CADA):
        alta, nota = None, ""
        while time.time() - inicio < tramo:
            ahora = {n: medir(procesos[n]) if n in procesos else [0] * 4 for n in ("sonus", "soloist", "avisos")}
            totales.append(en_la_ram(ahora))
            if not alta or totales[-1] > en_la_ram(alta):
                alta = ahora
            time.sleep(1)
        if (ultima := cancion()) != suena:
            suena, nota = ultima, "otra canción"
        sonus, motor, avisos = alta.values()
        print(
            f"{tramo:3}  {en_la_ram(alta):5.1f}  {motor[0]:7.1f} {motor[1]:8.1f}  {sum(avisos[:3]):6.1f}  {sum(sonus[:3]):6.1f}"
            f"  {sum(m[3] for m in alta.values()):6.1f}  {nota}",
            flush=True,
        )
    return sorted(totales)


def main():
    segundos = int(sys.argv[1]) if len(sys.argv) > 1 else 120
    procesos = buscar()
    if "sonus" not in procesos or "soloist" not in procesos:
        sys.exit("Abre Sonus, pon una canción y vuelve a pegar esto.")
    equipo()
    antes = trabajo(procesos)
    totales = mirar(procesos, segundos)
    parte = lambda p: totales[int(p * (len(totales) - 1))]
    print(f"\nEntre {totales[0]:.0f} y {totales[-1]:.0f} MB. La mitad del tiempo, {parte(0.5):.0f} o menos; el 90 %, {parte(0.9):.0f} o menos.")
    for nombre, (uso, veces) in trabajo(procesos).items():
        uso, veces = uso - antes[nombre][0], veces - antes[nombre][1]
        print(f"  {nombre}: {uso / segundos * 100:.1f} % de un procesador, y {veces} veces buscó algo que no estaba en la RAM")
    print("Datos del motor, estén en la RAM o aparte:")
    for tipo, lista in sorted(tipos(procesos["soloist"]).items(), key=lambda z: -sum(z[1])):
        if sum(lista) >= 0.1:
            print(f"  {tipo}: {sum(lista):.1f}, en {len(lista)}: {' '.join(f'{a:.1f}' for a in lista[:9])}")
    dentro, comprimido, ocupa = guardado()
    print(f"Todo lo que el equipo tiene comprimido: {dentro:.1f} MB que miden {comprimido:.1f} y ocupan {ocupa:.1f}")
    print("\nListo. Mándame una foto de todo esto, y dime si la música se cortó.")


if __name__ == "__main__":
    main()
