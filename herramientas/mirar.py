"""De paso: qué suelta el núcleo según cómo se le pida, y cuánto del programa del motor se usa de verdad."""

import os
import re
import signal
import subprocess
import sys
import time
from pathlib import Path

EXE, DATOS, CACHE = (Path(a).resolve() for a in sys.argv[1:4])
MB = 1 << 20
MUSICA = """
import os, signal, time
datos = bytearray(os.urandom(12 << 20) + bytes(range(256)) * (12 << 12))
def tocar(desde=0, hasta=len(datos)):
    for i in range(desde, hasta, 4096): datos[i] ^= 1
signal.signal(signal.SIGUSR1, lambda *_: tocar())
print("listo", flush=True)
donde = 0
while True:
    tocar(donde, donde + (512 << 10))
    donde = (donde + (512 << 10)) % (20 << 20)
    time.sleep(1)
"""


def sudo(orden):
    r = subprocess.run(["sudo", "sh", "-c", orden], capture_output=True, text=True)
    return (r.stdout + r.stderr).strip()


def memoria(p):
    v = dict(re.findall(r"^(\w+): +(\d+) kB", Path(f"/proc/{p}/smaps_rollup").read_text(), re.M))
    return {c: int(v[c]) / 1024 for c in ("Pss_Anon", "Pss_File", "SwapPss", "Referenced")}


def estado(grupo):
    v = dict(l.split() for l in (grupo / "memory.stat").read_text().splitlines())
    return " ".join(f"{c} {int(v[c]) / MB:.1f}" for c in ("anon", "file", "file_mapped")) + f" pgmajfault {v['pgmajfault']}"


def encender():
    orden = f"{EXE} -n Prueba-CI --integrator-name prueba-ci -D {DATOS} -C {CACHE} -z 100 -w 127.0.0.1:0"
    return subprocess.Popen(
        ["systemd-run", "--user", "--scope", "--quiet", "--collect", "sh", "-c", f"python3 -c '{MUSICA}' & exec {orden}"],
        stdout=open(DATOS / "salida.txt", "w"), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
    )


def procesos(grupo):
    r = {}
    for p in (grupo / "cgroup.procs").read_text().split():
        orden = Path(f"/proc/{p}/cmdline").read_bytes().split(b"\0")
        r["música" if b"python3" in orden[0] else "avisos" if b"crashpad" in b"".join(orden) else "motor"] = int(p)
    return r


def grupo_de(p):
    return Path("/sys/fs/cgroup" + Path(f"/proc/{p}/cgroup").read_text().strip().removeprefix("0::"))


def en_el_grupo(grupo, codigo, *argumentos):
    codigo = "import os,sys\nopen(sys.argv[1]+'/cgroup.procs','w').write('0')\n" + codigo
    r = subprocess.run(["sudo", "python3", "-c", codigo, str(grupo), *map(str, argumentos)], capture_output=True, text=True)
    if r.stderr:
        print(r.stderr[-300:])


RELEER = """
f = os.open(sys.argv[2], os.O_RDONLY)
if sys.argv[3] == 'si': os.posix_fadvise(f, 0, 0, os.POSIX_FADV_DONTNEED)
for d in range(0, os.fstat(f).st_size, 131072): os.posix_fadvise(f, d, 131072, os.POSIX_FADV_WILLNEED)
"""
TRAER = """
for p in sys.argv[2:]:
    m = open(f'/proc/{p}/mem', 'rb', 0)
    for l in open(f'/proc/{p}/maps'):
        if l.rstrip().endswith('/soloist'):
            a, b = (int(n, 16) for n in l.split()[0].split('-'))
            for d in range(a, b, 4096):
                try: m.seek(d); m.read(1)
                except OSError: pass
"""


def mostrar(que, quienes, grupo):
    partes = [f"{n}: datos {m['Pss_Anon']:.1f} programa {m['Pss_File']:.1f} aparte {m['SwapPss']:.1f}" for n, m in
              ((n, memoria(p)) for n, p in quienes.items())]
    zram = Path("/sys/block/zram0/mm_stat").read_text().split()
    print(f"  {que:16} {' | '.join(partes)} | {estado(grupo)} | zram {int(zram[0]) / MB:.1f} en {int(zram[1]) / MB:.1f}, {int(zram[2]) / MB:.1f}", flush=True)


def que_suelta(formas):
    p = encender()
    time.sleep(12)
    grupo = grupo_de(p.pid)
    quienes = procesos(grupo)
    print("del motor se cuentan al grupo", estado(grupo))
    en_el_grupo(grupo, RELEER, EXE, "si")
    for forma in formas:
        print(f"=== {forma}")
        os.kill(quienes["música"], signal.SIGUSR1)
        en_el_grupo(grupo, RELEER, EXE, "no")
        time.sleep(1)
        en_el_grupo(grupo, TRAER, quienes["motor"], quienes["avisos"])
        time.sleep(1)
        mostrar("todo cargado", quienes, grupo)
        for q in quienes.values():
            Path(f"/proc/{q}/clear_refs").write_text("1")
        time.sleep(5)
        sin_usar = {n: m["Pss_Anon"] - max(0, m["Referenced"] - m["Pss_File"]) for n, m in ((n, memoria(q)) for n, q in quienes.items())}
        usado = {n: round(memoria(q)["Referenced"], 1) for n, q in quienes.items()}
        print(f"  tocado en 5 s: {usado}")
        for cuanto, de_que in forma:
            inicio = time.time()
            try:
                (grupo / "memory.reclaim").write_text(f"{int(cuanto * MB)} swappiness={de_que}")
                fallo = ""
            except OSError as e:
                fallo = e.strerror
            mostrar(f"{cuanto} con {de_que}", quienes, grupo)
            print(f"  tardó {(time.time() - inicio) * 1000:.0f} ms {fallo}")
        time.sleep(10)
        mostrar("10 s después", quienes, grupo)
    p.terminate(); subprocess.run(["systemctl", "--user", "stop", grupo.name]); time.sleep(2)


def alrededor(bytes_, a_mano):
    """Cuánto del programa queda contado al partir, según cuántas páginas vecinas mapea el núcleo con cada una que se toca."""
    sudo(f"echo {bytes_} > /sys/kernel/debug/fault_around_bytes")
    f = os.open(EXE, os.O_RDONLY)
    os.posix_fadvise(f, 0, 0, os.POSIX_FADV_DONTNEED)
    if a_mano:
        while os.read(f, 1 << 20): pass
    os.close(f)
    p = encender()
    time.sleep(12)
    grupo = grupo_de(p.pid)
    m = memoria(procesos(grupo)["motor"])
    faltas = Path(f"/proc/{procesos(grupo)['motor']}/stat").read_text().rpartition(")")[2].split()
    print(f"vecinas {bytes_ >> 10} KB, {'leído entero antes' if a_mano else 'sin leerlo antes'}: programa {m['Pss_File']:.1f} MB; faltas {faltas[7]}, del disco {faltas[9]}", flush=True)
    p.terminate(); subprocess.run(["systemctl", "--user", "stop", grupo.name]); time.sleep(2)


print(os.uname().release, sudo("cat /sys/kernel/mm/lru_gen/enabled; mount -t debugfs none /sys/kernel/debug 2>/dev/null; cat /sys/kernel/debug/fault_around_bytes"), subprocess.run(["stat", "-f", "-c", "%T", EXE], capture_output=True, text=True).stdout.strip(), f"{EXE.stat().st_size / MB:.1f} MB")
for v in (65536, 16384, 4096):
    alrededor(v, True)
alrededor(65536, False)
que_suelta([[(20, 200)], [(20, "max")], [(30, 0), (20, 200)], [(30, 0), (20, "max")]])
