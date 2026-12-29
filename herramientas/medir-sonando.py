"""Mide qué ocupa Sonus en Linux mientras suena la música, y cuánto de eso no está usando.

    python3 herramientas/medir-sonando.py [segundos]

Va con Sonus abierto y una canción sonando. Muestra solo cantidades: ni canciones ni nada de la cuenta. No cambia nada en
Sonus. Al final le pide al sistema que guarde comprimido en la RAM lo que el motor tiene sin usar, que es lo que el sistema hace
solo cuando le falta memoria. Lo que haga falta vuelve al tocarlo.
"""

import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

CADA = 10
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
    """Datos, programa, imágenes y lo guardado aparte, en MB."""
    valores = dict(re.findall(r"^(\w+): +(\d+) kB", leer(f"/proc/{proceso}/smaps_rollup"), re.M))
    return [int(valores.get(c, 0)) / 1024 for c in ("Pss_Anon", "Pss_File", "Pss_Shmem", "SwapPss")]


def tipos(proceso):
    """Los datos de un proceso según de dónde salieron: por cada tipo, una lista con lo que ocupa y lo que tocó cada zona."""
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
            zonas.setdefault(tipo, []).append([0, 0])
        elif tipo and (valor := re.match(r"(Anonymous|Referenced): +(\d+) kB", linea)):
            zonas[tipo][-1][valor[1] == "Referenced"] = int(valor[2]) / 1024
    return {t: sorted(([a, min(a, r)] for a, r in z if a), reverse=True) for t, z in zonas.items()}


def cancion():
    """Algo que cambia con la canción, y cuánto dura. No dice cuál es."""
    try:
        orden = "busctl --user --json=short get-property org.mpris.MediaPlayer2.sonus /org/mpris/MediaPlayer2"
        orden = [*orden.split(), "org.mpris.MediaPlayer2.Player", "Metadata"]
        datos = json.loads(subprocess.run(orden, capture_output=True, text=True, timeout=2).stdout)["data"]
        return datos["mpris:trackid"]["data"], int(datos["mpris:length"]["data"]) // 1_000_000
    except (OSError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired):
        return None, 0


def zram():
    """Donde el sistema guarda comprimido lo que saca de la RAM, si es que lo tiene."""
    for linea in leer("/proc/swaps").splitlines()[1:]:
        if linea.startswith("/dev/zram"):
            return Path("/sys/block", Path(linea.split()[0]).name)


def guardado():
    """Lo que hay guardado comprimido y lo que ocupa así, en MB."""
    lugar = zram()
    numeros = leer(lugar / "mm_stat").split() if lugar else []
    return [int(n) / (1 << 20) for n in (numeros[0], numeros[2])] if numeros else [0, 0]


def lecturas(proceso):
    return int((leer(f"/proc/{proceso}/stat").rpartition(")")[2].split() or [0] * 10)[9])


def equipo():
    ram = int(re.search(r"\d+", leer("/proc/meminfo") or "0")[0]) / (1 << 20)
    cambios = " ".join(leer(f"/sys/kernel/mm/{c}").strip() for c in ("lru_gen/enabled", "transparent_hugepage/enabled"))
    print(f"núcleo {os.uname().release}, {ram:.0f} GB, {os.cpu_count()} hilos, swappiness {leer('/proc/sys/vm/swappiness').strip()}, {cambios}")
    if lugar := zram():
        algoritmo = re.search(r"\[(.*?)\]", leer(lugar / "comp_algorithm") or "[?]")[1]
        dentro, ocupa = guardado()
        print(f"zram {algoritmo} de {int(leer(lugar / 'disksize')) >> 30} GB: guarda {dentro:.0f} MB en {ocupa:.0f}")
    else:
        print("sin zram:", leer("/proc/swaps").replace("\n", " | "))


def renglon(segundo, medidas, nota=""):
    sonus, motor, avisos = (medidas[n] for n in ("sonus", "soloist", "avisos"))
    total = sum(sum(m[:3]) for m in medidas.values())
    print(
        f"{segundo:4}  {total:5.1f}  {motor[0]:7.1f} {motor[1]:8.1f}  {sum(avisos[:3]):6.1f}  {sum(sonus[:3]):6.1f}"
        f"  {sum(m[3] for m in medidas.values()):6.1f}  {nota}",
        flush=True,
    )


def medir_todo(procesos):
    return {n: medir(procesos[n]) if n in procesos else [0] * 4 for n in ("sonus", "soloist", "avisos")}


def total(medidas):
    return sum(sum(m[:3]) for m in medidas.values())


def mirar(procesos, segundos):
    """Una medida por segundo. Muestra la más alta de cada diez, y devuelve los datos del motor en el peor momento."""
    print(f"\nCambia de canción cada medio minuto. Tarda {segundos} segundos en decir algo más.")
    print("  s  total   motor: datos programa  avisos  Sonus  aparte")
    peor, en_lo_peor, suena, inicio = 0, {}, cancion()[0], time.time()
    for tramo in range(CADA, segundos + 1, CADA):
        alta, nota = None, ""
        while time.time() - inicio < tramo:
            ahora = medir_todo(procesos)
            if not alta or total(ahora) > total(alta):
                alta = ahora
            if total(ahora) > peor + 1:
                peor, en_lo_peor = total(ahora), tipos(procesos["soloist"])
            time.sleep(1)
        ultima, dura = cancion()
        if ultima != suena:
            suena, nota = ultima, f"otra canción, de {dura // 60}:{dura % 60:02}"
        renglon(tramo, alta, nota)
    return en_lo_peor


def mostrar(titulo, zonas, usado=False):
    print(titulo)
    for tipo, lista in sorted(zonas.items(), key=lambda z: -sum(a for a, _ in z[1])):
        if (suma := sum(a for a, _ in lista)) >= 0.1:
            tocado = f", usa {sum(r for _, r in lista):.1f}" if usado else ""
            print(f"  {tipo}: {suma:.1f}{tocado}, en {len(lista)}: {' '.join(f'{a:.1f}' for a, _ in lista[:9])}")


def guardar_aparte(procesos, sin_usar):
    """La prueba: que el sistema guarde comprimido lo que el motor no usa."""
    grupo = Path("/sys/fs/cgroup" + re.search(r"^0::(.*)", leer(f"/proc/{procesos['sonus']}/cgroup"), re.M)[1])
    if not zram():
        return print("\nEste equipo no tiene zram: aquí no hay nada más que probar.")
    if set(leer(grupo / "cgroup.procs").split()) - {str(p) for p in procesos.values()}:
        return print("\nSonus comparte su grupo con otros programas: aquí no hay nada más que probar.")
    print(f"\nAhora el sistema guarda comprimidos {sin_usar:.0f} MB sin usar. Fíjate si la música se corta.")
    antes, faltas = guardado(), sum(map(lecturas, procesos.values()))
    inicio = time.time()
    try:
        (grupo / "memory.reclaim").write_text(f"{int(sin_usar * (1 << 20))} swappiness=200")
    except OSError as e:
        print(f"  el sistema contesta: {e.strerror}")
    dentro, ocupa = (d - a for d, a in zip(guardado(), antes))
    print(f"  tardó {(time.time() - inicio) * 1000:.0f} ms: {dentro:.1f} MB quedaron en {ocupa:.1f}")
    print("  s  total   motor: datos programa  avisos  Sonus  aparte")
    for segundo in (1, 10, 30, 60):
        time.sleep(max(0, inicio + segundo - time.time()))
        vuelven = sum(map(lecturas, procesos.values())) - faltas
        renglon(segundo, medir_todo(procesos), f"{vuelven} veces fue a buscar algo")


def main():
    segundos = int(sys.argv[1]) if len(sys.argv) > 1 else 180
    procesos = buscar()
    if "sonus" not in procesos or "soloist" not in procesos:
        sys.exit("Abre Sonus, pon una canción y vuelve a pegar esto.")
    equipo()
    en_lo_peor = mirar(procesos, segundos)
    mostrar("\nDatos del motor en el momento más alto:", en_lo_peor)
    motor = [procesos[n] for n in ("soloist", "avisos") if n in procesos]
    for proceso in motor:
        Path(f"/proc/{proceso}/clear_refs").write_text("1")
    time.sleep(CADA)
    zonas = [tipos(p) for p in motor]
    mostrar(f"Ahora, y lo que usa en {CADA} segundos:", zonas[0], True)
    guardar_aparte(procesos, sum(a - r for z in zonas for lista in z.values() for a, r in lista))
    print("\nListo. Mándame una foto de todo esto, y dime si la música se cortó.")


if __name__ == "__main__":
    main()
