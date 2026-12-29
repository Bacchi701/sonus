"""De paso: cuánto del programa del motor queda contado según cómo se haya traído a la RAM."""

import collections
import json
import mmap
import os
import re
import struct
import subprocess
import sys
import time
from pathlib import Path

EXE, DATOS, CACHE = (Path(a).resolve() for a in sys.argv[1:4])
MB, PAGINA = 1 << 20, 4096


def sudo(orden):
    r = subprocess.run(["sudo", "sh", "-c", orden], capture_output=True, text=True)
    return (r.stdout + r.stderr).strip()


def como_root(codigo, *argumentos):
    r = subprocess.run(["sudo", "python3", "-c", codigo, *map(str, argumentos)], capture_output=True, text=True)
    if r.stderr:
        print("  ", r.stderr[-300:])
    return r.stdout


def soltar():
    f = os.open(EXE, os.O_RDONLY)
    os.posix_fadvise(f, 0, 0, os.POSIX_FADV_DONTNEED)
    os.close(f)


def traer(modo):
    inicio = time.time()
    f = os.open(EXE, os.O_RDONLY)
    largo = os.fstat(f).st_size
    if modo == "leer":
        while os.read(f, MB):
            pass
    elif modo == "leer a saltos":
        os.posix_fadvise(f, 0, 0, os.POSIX_FADV_RANDOM)
        while os.read(f, MB):
            pass
    elif modo.startswith("pedir"):
        paso = int(modo.split()[1]) << 10
        for d in range(0, largo, paso):
            os.posix_fadvise(f, d, paso, os.POSIX_FADV_WILLNEED)
    os.close(f)
    pedido = time.time() - inicio
    time.sleep(1)
    return pedido * 1000


TAMANOS = """
import collections, mmap, os, struct, sys
f = os.open(sys.argv[1], os.O_RDONLY); n = os.fstat(f).st_size // 4096
import ctypes
libc = ctypes.CDLL(None, use_errno=True)
libc.mmap.restype = ctypes.c_void_p
libc.mmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_long]
a = libc.mmap(None, n * 4096, 1, 1, f, 0)
vec = (ctypes.c_ubyte * n)()
libc.mincore.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p]
libc.mincore(a, n * 4096, vec)
esta = [v & 1 for v in vec]
for i in range(n):
    if esta[i]: ctypes.string_at(a + i * 4096, 1)
pm = open('/proc/self/pagemap', 'rb'); pm.seek(a // 4096 * 8)
marcos = struct.unpack(f'{n}Q', pm.read(n * 8))
kf = open('/proc/kpageflags', 'rb', 0)
largos, actual = collections.Counter(), 0
for i in range(n):
    if not esta[i] or not marcos[i] >> 63: continue
    kf.seek((marcos[i] & ((1 << 55) - 1)) * 8); b = struct.unpack('Q', kf.read(8))[0]
    if b >> 16 & 1: actual += 1
    else:
        if actual: largos[actual * 4] += 1
        actual = 1
if actual: largos[actual * 4] += 1
print('en la RAM', sum(esta) * 4096 >> 20, 'MB; en trozos de KB:', ', '.join(f'{k}x{v}' for k, v in sorted(largos.items())))
"""


def encender():
    orden = [EXE, "-n", "Prueba-CI", "--integrator-name", "prueba-ci", "-D", DATOS, "-C", CACHE, "-z", "100", "-w", "127.0.0.1:0"]
    p = subprocess.Popen(["systemd-run", "--user", "--scope", "--quiet", "--collect", *map(str, orden)],
                         stdout=open(DATOS / "salida.txt", "w"), stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
    time.sleep(10)
    grupo = Path("/sys/fs/cgroup" + Path(f"/proc/{p.pid}/cgroup").read_text().strip().removeprefix("0::"))
    otros = [int(q) for q in (grupo / "cgroup.procs").read_text().split() if int(q) != p.pid]
    return p, grupo, otros


def apagar(p):
    p.terminate()
    p.wait()
    time.sleep(2)


def del_programa(p):
    """Lo que un proceso tiene del archivo del motor sin haberlo cambiado, y su PSS, en MB."""
    suma, pss, dentro = 0, 0, False
    for l in Path(f"/proc/{p}/smaps").read_text().splitlines():
        if re.match(r"[0-9a-f]+-[0-9a-f]+ ", l):
            dentro = l.endswith("/soloist")
        elif dentro and (v := re.match(r"(Rss|Anonymous|Pss): +(\d+) kB", l)):
            if v[1] == "Pss":
                pss += int(v[2])
            else:
                suma += int(v[2]) * (1 if v[1] == "Rss" else -1)
    return suma / 1024, pss / 1024


def faltas(p):
    v = Path(f"/proc/{p}/stat").read_text().rpartition(")")[2].split()
    return int(v[7]), int(v[9])


TOCADAS = """
import json, struct, sys
pm = open(f'/proc/{sys.argv[1]}/pagemap', 'rb'); r = []
for l in open(f'/proc/{sys.argv[1]}/maps'):
    if not l.rstrip().endswith('/soloist'): continue
    a, b = (int(n, 16) for n in l.split()[0].split('-')); d = int(l.split()[2], 16)
    pm.seek(a // 4096 * 8)
    for i, v in enumerate(struct.unpack(f'{(b - a) // 4096}Q', pm.read((b - a) // 4096 * 8))):
        if v >> 63 and v >> 61 & 1: r.append((d // 4096) + i)
print(json.dumps(r))
"""
TOCAR = """
import json, sys, time
mapas = []
for l in open(f'/proc/{sys.argv[1]}/maps'):
    if l.rstrip().endswith('/soloist'):
        a, b = (int(n, 16) for n in l.split()[0].split('-')); d = int(l.split()[2], 16)
        mapas.append((d // 4096, (d + b - a) // 4096, a))
m = open(f'/proc/{sys.argv[1]}/mem', 'rb', 0); inicio = time.time()
for p in json.load(open(sys.argv[2])):
    for d, h, a in mapas:
        if d <= p < h:
            m.seek(a + (p - d) * 4096); m.read(1); break
print(f'{(time.time() - inicio) * 1000:.0f}')
"""

print(os.uname().release, sudo("mount -t debugfs none /sys/kernel/debug 2>/dev/null; cat /sys/kernel/debug/fault_around_bytes"),
      subprocess.run(["stat", "-f", "-c", "%T", EXE], capture_output=True, text=True).stdout.strip(), f"{EXE.stat().st_size / MB:.1f} MB",
      sudo("cat /sys/block/*/queue/read_ahead_kb | sort | uniq -c | tr '\\n' ' '"))
MODOS = ["leer", "leer a saltos", "pedir 128", "pedir 4", "nada"]
print("=== Al partir")
tocadas = None
for vecinas in (65536, 4096):
    sudo(f"echo {vecinas} > /sys/kernel/debug/fault_around_bytes")
    for modo in MODOS:
        soltar()
        antes = como_root(TAMANOS, EXE).strip()
        demora = traer(modo)
        dentro = como_root(TAMANOS, EXE).strip()
        soltar_y_otra = modo != "nada"
        p, grupo, otros = encender()
        rss, pss = del_programa(p.pid)
        aux = [del_programa(q)[0] for q in otros]
        print(f"vecinas {vecinas >> 10:2} KB, {modo:14}: motor {rss:5.1f} MB, avisos {sum(aux):4.1f}; faltas {faltas(p.pid)}; pedirlo {demora:.0f} ms; {dentro}; antes {antes[:16]}", flush=True)
        if vecinas == 4096 and modo == "pedir 4":
            tocadas = json.loads(como_root(TOCADAS, p.pid))
            Path(DATOS / "tocadas.json").write_text(json.dumps(tocadas))
            ventanas = len({t // 16 for t in tocadas})
            print(f"  de verdad toca {len(tocadas) * 4 / 1024:.1f} MB, en {ventanas} ventanas de 64 KB ({ventanas / 16:.1f} MB)")
        apagar(p)
sudo("echo 65536 > /sys/kernel/debug/fault_around_bytes")
print("=== Después de recuperar, volver a tocar lo mismo que al partir")
for modo in MODOS:
    soltar()
    traer(modo)
    p, grupo, otros = encender()
    for q in [p.pid, *otros]:
        Path(f"/proc/{q}/clear_refs").write_text("1")
    time.sleep(3)
    for q in (grupo, ):
        try:
            (q / "memory.reclaim").write_text("60M swappiness=0")
        except OSError:
            pass
    queda = del_programa(p.pid)[0]
    fuera = como_root(TAMANOS, EXE).strip()
    # La medida anterior trae todo de vuelta: se suelta de nuevo lo que nadie mapea.
    soltar()
    traer(modo)
    antes, reposo = faltas(p.pid), del_programa(p.pid)[0]
    demora = como_root(TOCAR, p.pid, DATOS / "tocadas.json").strip()
    crecido = del_programa(p.pid)[0]
    print(f"{modo:14}: quedó en {queda:.1f} MB, en reposo {reposo:.1f}, al tocar {crecido:.1f} en {demora} ms; faltas {tuple(b - a for a, b in zip(antes, faltas(p.pid)))}; {fuera[:60]}", flush=True)
    apagar(p)
