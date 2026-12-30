"""Mide qué ocupa Sonus en Linux mientras suena la música, cuánto quedó comprimido y cuánto trabaja.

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
CAMBIOS = (10, 55)
"""Cuándo se pide cambiar de canción. Después de la última se la deja sonar, que es lo que pasa casi siempre."""
REPOSO = 27
"""A los tantos segundos de empezar una canción, Sonus ya terminó de apartar lo que sobra de ella y de la anterior."""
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
    """En MB: sus datos con sus imágenes, que es lo que cuenta Sonus; las copias de lo que está en el disco, que solo cuenta el
    Monitor del sistema; y los datos que quedaron aparte."""
    valores = dict(re.findall(r"^(\w+): +(\d+) kB", leer(f"/proc/{proceso}/smaps_rollup"), re.M))
    datos, imagenes, copias, aparte = (int(valores.get(c, 0)) / 1024 for c in ("Pss_Anon", "Pss_Shmem", "Pss_File", "SwapPss"))
    return datos + imagenes, copias, aparte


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
    """De cada uno: segundos de procesador, veces que buscó algo que no tenía en la RAM, y MB que leyó del disco."""
    hecho = {}
    for nombre, proceso in procesos.items():
        partes = leer(f"/proc/{proceso}/stat").rpartition(")")[2].split() or ["0"] * 13
        leido = re.search(r"^read_bytes: (\d+)", leer(f"/proc/{proceso}/io"), re.M)
        uso = (int(partes[11]) + int(partes[12])) / os.sysconf("SC_CLK_TCK")
        hecho[nombre] = (uso, int(partes[9]), int(leido[1]) / (1 << 20) if leido else 0)
    return hecho


def hilos(proceso):
    """De cada hilo de la app: cómo se llama y los segundos de procesador que lleva."""
    hallados = {}
    for hilo in Path(f"/proc/{proceso}/task").glob("*"):
        if uso := leer(hilo / "schedstat").split():
            hallados[hilo.name] = (leer(hilo / "comm").strip(), int(uso[0]) / 1e9)
    return hallados


def equipo():
    ram = int(re.search(r"\d+", leer("/proc/meminfo") or "0")[0]) / (1 << 20)
    cambios = " ".join(leer(f"/sys/kernel/mm/{c}").strip() for c in ("lru_gen/enabled", "transparent_hugepage/enabled"))
    print(f"núcleo {os.uname().release}, {ram:.0f} GB, {os.cpu_count()} hilos, swappiness {leer('/proc/sys/vm/swappiness').strip()}, {cambios}")
    if lugar := zram():
        algoritmo = re.search(r"\[(.*?)\]", leer(lugar / "comp_algorithm") or "[?]")[1]
        print(f"zram {algoritmo} de {int(leer(lugar / 'disksize')) >> 30} GB")
    else:
        print("sin zram:", leer("/proc/swaps").replace("\n", " | "))


def mirar(procesos, segundos):
    """Una medida por segundo. Muestra la más alta de cada tramo, y devuelve lo que se vio."""
    print(f"\nEsto te va a decir cuándo cambiar de canción. Termina solo, en {segundos} segundos.")
    print("  s  Sonus marca:  motor  la app   aparte   Monitor del sistema")
    totales, saltos, suena, desde = [], [], cancion(), None
    inicio, buscaba, vistos = time.time(), trabajo(procesos)["soloist"][1], hilos(procesos["sonus"])
    al_partir = dict(vistos)
    for tramo in range(CADA, segundos + 1, CADA):
        alta, nota = None, ""
        if tramo - CADA in CAMBIOS:
            print("     >>> Cambia de canción ahora." + (" Después déjala sonar." if tramo - CADA == CAMBIOS[-1] else ""), flush=True)
        while (lleva := time.time() - inicio) < tramo:
            ahora = {n: medir(procesos[n]) if n in procesos else (0, 0, 0) for n in ("sonus", "soloist", "avisos")}
            if (ultima := cancion()) != suena:
                suena, desde, nota = ultima, lleva, "otra canción"
            marca = sum(m[0] for m in ahora.values())
            hecho = trabajo(procesos)
            totales.append((marca, None if desde is None else lleva - desde, hecho["sonus"][0]))
            saltos.append((round(lleva), hecho["soloist"][1] - buscaba))
            buscaba = hecho["soloist"][1]
            # Los hilos que terminan se pierden de vista: vale lo último que se les vio.
            vistos |= hilos(procesos["sonus"])
            if not alta or marca > alta[0]:
                alta = (marca, ahora)
            time.sleep(max(0, inicio + round(lleva) + 1 - time.time()))
        marca, partes = alta
        copias, aparte = (sum(m[i] for m in partes.values()) for i in (1, 2))
        print(
            f"{tramo:3}  {marca:11.1f}   {marca - partes['sonus'][0]:5.1f}  {partes['sonus'][0]:6.1f}   {aparte:6.1f}   {marca + copias:7.1f}  {nota}",
            flush=True,
        )
    por_hilo = {}
    for hilo, (nombre, uso) in vistos.items():
        por_hilo[nombre] = por_hilo.get(nombre, 0) + uso - al_partir.get(hilo, ("", 0))[1]
    return totales, saltos, por_hilo


def resumir(totales):
    """Lo que marca Sonus al empezar cada canción y después, y lo que trabaja en cada caso."""
    parte = lambda cuales, p: sorted(cuales)[int(p * (len(cuales) - 1))]
    empezando = lambda lleva: lleva is not None and lleva < REPOSO
    for cuando, cual in ((f"Los primeros {REPOSO} segundos de cada canción", True), ("Después", False)):
        if cuales := [mb for mb, lleva, _ in totales if empezando(lleva) == cual]:
            trabaja = [b[2] - a[2] for a, b in zip(totales, totales[1:]) if empezando(b[1]) == cual] or [0]
            print(
                f"{cuando}: entre {min(cuales):.0f} y {max(cuales):.0f} MB; la mitad del tiempo, {parte(cuales, 0.5):.0f} o menos. "
                f"Sonus trabaja {sum(trabaja) / len(trabaja) * 1000:.0f} ms por segundo."
            )


def main():
    segundos = int(sys.argv[1]) if len(sys.argv) > 1 else 120
    procesos = buscar()
    if "sonus" not in procesos or "soloist" not in procesos:
        sys.exit("Abre Sonus, pon una canción y vuelve a pegar esto.")
    equipo()
    antes = trabajo(procesos)
    totales, saltos, por_hilo = mirar(procesos, segundos)
    print()
    resumir(totales)
    for nombre, hecho in trabajo(procesos).items():
        uso, veces, leido = (a - b for a, b in zip(hecho, antes[nombre]))
        print(f"  {nombre}: {uso / segundos * 100:.1f} % de un procesador, {veces} veces buscó algo que no tenía en la RAM, {leido:.0f} MB del disco")
    mayores = sorted(por_hilo.items(), key=lambda h: -h[1])
    print("  segundos de cada hilo de Sonus:", ", ".join(f"{nombre} {uso:.2f}" for nombre, uso in mayores if uso >= 0.01))
    print("Segundos en que el motor buscó más de 100:", *(f"{s}({n})" for s, n in saltos if n > 100))
    print("Datos del motor, estén en la RAM o aparte:")
    for tipo, lista in sorted(tipos(procesos["soloist"]).items(), key=lambda z: -sum(z[1])):
        if sum(lista) >= 0.1:
            print(f"  {tipo}: {sum(lista):.1f}, en {len(lista)}: {' '.join(f'{a:.1f}' for a in lista[:9])}")
    dentro, comprimido, ocupa = guardado()
    print(f"Todo lo que el equipo tiene comprimido: {dentro:.1f} MB que miden {comprimido:.1f} y ocupan {ocupa:.1f}")
    print("\nListo. Mándame una foto de todo esto, y dime si la música se cortó.")


if __name__ == "__main__":
    main()
