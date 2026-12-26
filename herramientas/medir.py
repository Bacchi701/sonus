"""Usa Chincol como lo haría una persona, en un Windows real, y mide la RAM de los tres casos.

Necesita la app compilada con `--features simulacion`, el motor de `examples/soloist_simulado.rs` y
Pillow. El servidor de mentira lo abre este mismo programa. Ejemplo:

    python herramientas/medir.py --app target/…/Chincol.exe --motor target/…/soloist_simulado.exe

Con `--pausa` espera los 10 minutos de verdad para medir el tercer caso.
"""

import argparse
import ctypes
import json
import os
import subprocess
import sys
import time
import urllib.request
from ctypes import wintypes as w
from pathlib import Path

from PIL import Image, ImageGrab

AQUI = Path(__file__).resolve().parent
MB = 1024 * 1024
u, k, ps, dwm = (ctypes.WinDLL(n, use_last_error=True) for n in ("user32", "kernel32", "psapi", "dwmapi"))
u.FindWindowW.restype = u.FindWindowExW.restype = u.GetForegroundWindow.restype = w.HWND
u.FindWindowExW.argtypes = [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR]
u.PostMessageW.argtypes = u.SendMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.GetClientRect.argtypes = u.GetWindowRect.argtypes = [w.HWND, ctypes.POINTER(w.RECT)]
u.ClientToScreen.argtypes = [w.HWND, ctypes.POINTER(w.POINT)]
u.SetWindowPos.argtypes = [w.HWND, w.HWND] + [ctypes.c_int] * 4 + [w.UINT]
u.SetForegroundWindow.argtypes = u.IsWindowVisible.argtypes = [w.HWND]
k.OpenProcess.restype = w.HANDLE
k.CloseHandle.argtypes = [w.HANDLE]
ps.GetProcessMemoryInfo.argtypes = [w.HANDLE, ctypes.c_void_p, w.DWORD]

VENTANA, OCULTA = "Chincol.Ventana", "Chincol.Oculta"
WM_CLOSE, WM_KEYDOWN, WM_CHAR, WM_MOUSEMOVE, WM_BANDEJA = 0x10, 0x100, 0x102, 0x200, 0x8002
ABAJO, ARRIBA, DOBLE, RUEDA = 0x201, 0x202, 0x203, 0x20A
RETORNO, ESCAPE = 0x0D, 0x1B


class Contadores(ctypes.Structure):
    """PROCESS_MEMORY_COUNTERS_EX2"""

    _fields_ = [("cb", w.DWORD), ("fallos", w.DWORD)] + [
        (n, ctypes.c_size_t)
        for n in ("pico", "total", "a", "b", "c", "d", "pagina", "pico_pagina", "reservada", "privada")
    ] + [("e", ctypes.c_uint64)]


class Entrada(ctypes.Structure):
    """PROCESSENTRY32W"""

    _fields_ = [
        ("largo", w.DWORD),
        ("uso", w.DWORD),
        ("id", w.DWORD),
        ("monton", ctypes.c_size_t),
        ("modulo", w.DWORD),
        ("hilos", w.DWORD),
        ("padre", w.DWORD),
        ("prioridad", w.LONG),
        ("banderas", w.DWORD),
        ("exe", w.WCHAR * 260),
    ]


def procesos():
    k.CreateToolhelp32Snapshot.restype = w.HANDLE
    foto = w.HANDLE(k.CreateToolhelp32Snapshot(2, 0))
    e = Entrada(largo=ctypes.sizeof(Entrada))
    sigue = k.Process32FirstW(foto, ctypes.byref(e))
    while sigue:
        yield e.id, e.padre, e.exe, e.hilos
        sigue = k.Process32NextW(foto, ctypes.byref(e))
    k.CloseHandle(foto)


def memoria(id_):
    p = k.OpenProcess(0x1000 | 0x400 | 0x10, False, id_)
    if not p:
        return None
    c = Contadores(cb=ctypes.sizeof(Contadores))
    bien = ps.GetProcessMemoryInfo(p, ctypes.byref(c), c.cb)
    k.CloseHandle(p)
    return {"privada": c.privada / MB, "total": c.total / MB, "reservada": c.reservada / MB} if bien else None


def medir(etiqueta, segundos=6):
    """Muestras de un segundo de la app y de todo lo que cuelga de ella."""
    muestras, vistos = [], {}
    for _ in range(segundos):
        arbol, suma = {APP.pid}, {"app": 0.0, "motor": 0.0, "app_total": 0.0, "app_reservada": 0.0}
        todos = list(procesos())
        for _ in range(3):
            arbol |= {id_ for id_, padre, _, _ in todos if padre in arbol}
        for id_, _, exe, hilos in todos:
            if id_ in arbol and (m := memoria(id_)):
                es_app = id_ == APP.pid
                suma["app" if es_app else "motor"] += m["privada"]
                if es_app:
                    suma["app_total"], suma["app_reservada"] = m["total"], m["reservada"]
                vistos[f"{exe} {id_}"] = f"{m['privada']:.1f} MB, {hilos} hilos"
        muestras.append(suma)
        time.sleep(1)
    r = {c: round(max(m[c] for m in muestras), 2) for c in muestras[0]}
    r["procesos"] = vistos
    RESULTADOS[etiqueta] = r
    print(f"{etiqueta}: app {r['app']} MB, lo demás {r['motor']} MB  {vistos}", flush=True)
    return r


# ---- Manos y ojos ------------------------------------------------------------------------------


def esperar(que, plazo=20.0, motivo="algo"):
    limite = time.time() + plazo
    while time.time() < limite:
        if r := que():
            return r
        time.sleep(0.1)
    foto("se-quedo-esperando")
    raise SystemExit(f"Se acabó el tiempo esperando {motivo}")


def ventana():
    h = u.FindWindowW(VENTANA, None)
    return h if h and u.IsWindowVisible(h) else None


def raton(x, y, *mensajes):
    h, donde = ventana(), (y << 16) | (x & 0xFFFF)
    u.PostMessageW(h, WM_MOUSEMOVE, 0, donde)
    for m in mensajes:
        u.PostMessageW(h, m, 1 if m in (ABAJO, DOBLE) else 0, donde)


def clic(x, y, pausa=0.8):
    raton(x, y, ABAJO, ARRIBA)
    time.sleep(pausa)


def doble(x, y, pausa=1.5):
    raton(x, y, ABAJO, ARRIBA, DOBLE, ARRIBA)
    time.sleep(pausa)


def rueda(x, y, pasos, cada=0.03):
    p = w.POINT(x, y)
    u.ClientToScreen(ventana(), ctypes.byref(p))
    raton(x, y)
    for _ in range(abs(pasos)):
        giro = (120 if pasos > 0 else -120) & 0xFFFF
        u.PostMessageW(ventana(), RUEDA, giro << 16, ((p.y & 0xFFFF) << 16) | (p.x & 0xFFFF))
        time.sleep(cada)


def campo():
    h = u.FindWindowExW(ventana(), None, "EDIT", None)
    return h if h and u.IsWindowVisible(h) else None


def escribir(texto, intro=True):
    h = esperar(campo, motivo="el campo de texto")
    for letra in texto:
        u.PostMessageW(h, WM_CHAR, ord(letra), 1)
    if intro:
        time.sleep(0.2)
        u.PostMessageW(h, WM_KEYDOWN, RETORNO, 1)


def tamano(an, al):
    """Cambia el interior de la ventana a ese tamaño y la deja en una esquina."""
    h, fuera, dentro = ventana(), w.RECT(), w.RECT()
    u.GetWindowRect(h, ctypes.byref(fuera))
    u.GetClientRect(h, ctypes.byref(dentro))
    an += fuera.right - fuera.left - dentro.right
    al += fuera.bottom - fuera.top - dentro.bottom
    u.SetWindowPos(h, None, 20, 20, an, al, 0x14)
    time.sleep(0.6)


def foto(nombre, con_borde=False):
    CAPTURAS.mkdir(parents=True, exist_ok=True)
    h, r = ventana(), w.RECT()
    if not h:
        ImageGrab.grab().save(CAPTURAS / f"{nombre}.png")
        return
    u.SetForegroundWindow(h)
    time.sleep(0.3)
    if con_borde and dwm.DwmGetWindowAttribute(w.HWND(h), 9, ctypes.byref(r), 16) == 0:
        caja = (r.left, r.top, r.right, r.bottom)
    else:
        p = w.POINT(0, 0)
        u.ClientToScreen(h, ctypes.byref(p))
        u.GetClientRect(h, ctypes.byref(r))
        caja = (p.x, p.y, p.x + r.right, p.y + r.bottom)
    ImageGrab.grab(caja).save(CAPTURAS / f"{nombre}.png")


def abrir(**entorno):
    global APP
    APP = subprocess.Popen([str(A.app)], env=ENTORNO | entorno)
    esperar(ventana, 15, "la ventana")
    u.SetWindowPos(ventana(), None, 20, 20, 0, 0, 0x15)


def cerrar():
    """Pide salir del todo, como desde el menú de la bandeja."""
    u.PostMessageW(u.FindWindowW(OCULTA, None), WM_CLOSE, 0, 0)
    codigo = APP.wait(15)
    quedan = [exe for _, _, exe, _ in procesos() if "soloist" in exe.lower()]
    comprobar(codigo == 0 and not quedan, f"sale limpio (código {codigo}, quedan {quedan})")


def control(ruta):
    with urllib.request.urlopen(f"{BASE}/control/{ruta}", timeout=10, context=SIN_REVISAR) as r:
        return json.load(r)


def comprobar(bien, que):
    print(("bien: " if bien else "FALLA: ") + que, flush=True)
    RESULTADOS["comprobaciones"].append([bool(bien), que])


# ---- El recorrido ------------------------------------------------------------------------------


def preparar():
    foto("1-conectar")
    clic(560, 520)
    escribir("0123456789abcdef0123456789abcdef")
    # Cuando pide la clave, el campo queda vacío y es el del segundo paso.
    esperar(lambda: any("/api/token" in p for p in control("pedidos")), motivo="el inicio de sesión")
    time.sleep(1.5)
    foto("2-instalar")
    clic(560, 460)
    escribir("clave-de-prueba-1234567890")
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    time.sleep(1)
    foto("3-emparejar")
    control("emparejar")
    time.sleep(2.5)
    foto("4-lista")


def usar():
    """Recorre lo que más memoria pide: listas largas, carátulas, búsquedas y fichas."""
    doble(700, 520)
    m = control("motor")
    comprobar(m["estado"] == "playing" and m["indice"] == 3, f"suena la canción elegida ({m['pista']})")
    foto("5-sonando", True)
    rueda(700, 500, -120)
    time.sleep(1)
    rueda(150, 500, -14)
    time.sleep(0.8)
    foto("6-listas")
    rueda(150, 500, 30)
    for y in (375, 430, 485, 540):
        clic(150, y, 1.0)
        rueda(700, 500, -25)
        time.sleep(0.6)
    clic(150, 230, 0.4)
    escribir("viento", intro=False)
    time.sleep(1.8)
    foto("7-buscar", True)
    rueda(700, 500, -20)
    clic(146, 275, 1.2)
    clic(150, 430, 1.2)
    foto("8-album")
    clic(236, 275, 1.2)
    clic(150, 375, 1.5)
    foto("9-artista")


def teclas():
    antes = control("motor")["estado"]
    u.keybd_event(0xB3, 0, 0, 0)
    u.keybd_event(0xB3, 0, 2, 0)
    time.sleep(0.8)
    comprobar(control("motor")["estado"] != antes, "la tecla multimedia pausa y sigue")
    if control("motor")["estado"] != "playing":
        u.PostMessageW(ventana(), WM_KEYDOWN, 0x20, 1)
        time.sleep(0.8)
        comprobar(control("motor")["estado"] == "playing", "la barra espaciadora sigue la canción")


def recorrido():
    abrir()
    preparar()
    usar()
    teclas()
    medir("ventana, recién usada")
    time.sleep(45)
    medir("1. ventana abierta, con música")
    foto("10-quieta")
    u.PostMessageW(ventana(), WM_CLOSE, 0, 0)
    esperar(lambda: not ventana(), motivo="que se cierre la ventana")
    time.sleep(3)
    medir("bandeja, recién cerrada")
    time.sleep(30)
    medir("2. en la bandeja, con música", 10)
    comprobar(control("motor")["estado"] == "playing", "la música sigue con la ventana cerrada")
    if A.pausa:
        control("orden?command=pause")
        inicio = time.time()
        esperar(lambda: not control("motor")["conectado"], 620, "que se apague el motor")
        print(f"el motor se apagó a los {time.time() - inicio:.0f} s", flush=True)
        time.sleep(max(0, 605 - (time.time() - inicio)))
        medir("3. en pausa más de 10 minutos", 15)
    # Volver desde la bandeja y retomar.
    u.PostMessageW(u.FindWindowW(OCULTA, None), WM_BANDEJA, 0, 0x400)
    esperar(ventana, motivo="que vuelva la ventana")
    time.sleep(1.5)
    foto("11-de-vuelta")
    if A.pausa:
        clic(203, 108, 4)
        m = control("motor")
        comprobar(m["estado"] == "playing" and m["posicion"] > 20_000, f"retoma donde iba ({m['posicion']} ms)")
    cerrar()


def con_lastre():
    """El motor pide 150 MB y Windows no le deja pasar del límite."""
    abrir(CHINCOL_LASTRE_MB="150")
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    time.sleep(4)
    m = medir("motor que quiere 150 MB")
    comprobar(m["motor"] <= 57, f"Windows respeta el límite del motor ({m['motor']} MB)")
    cerrar()


def ventanas_de(ids):
    """Título de las ventanas a la vista de esos procesos."""
    halladas = []

    @ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def mirar(h, _):
        id_ = w.DWORD()
        u.GetWindowThreadProcessId(w.HWND(h), ctypes.byref(id_))
        if id_.value in ids and u.IsWindowVisible(h):
            titulo = ctypes.create_unicode_buffer(200)
            u.GetWindowTextW(w.HWND(h), titulo, 200)
            halladas.append(titulo.value)
        return True

    u.EnumWindows(mirar, 0)
    return halladas


def de_verdad():
    """Descarga el motor de Spotify, revisa su firma y lo enciende. Sin cuenta no puede sonar."""
    global ENTORNO
    antes, datos = ENTORNO, CAPTURAS.parent / "datos-reales"
    datos.mkdir(exist_ok=True)
    (datos / "ajustes.json").write_text('{"con_biblioteca":false}')
    ENTORNO = {c: v for c, v in antes.items() if c not in ("CHINCOL_SIMULACION", "CHINCOL_MOTOR")}
    ENTORNO["CHINCOL_DATOS"] = str(datos)
    abrir()
    time.sleep(1)
    foto("20-instalar")
    escribir("clave-falsa-solo-para-probar")
    time.sleep(1.5)
    foto("21-descargando")
    inicio = time.time()
    motor = lambda: [id_ for id_, _, exe, _ in procesos() if exe.lower() == "soloist.exe"]
    esperar(lambda: len(motor()) >= 2, 120, "el motor de verdad")
    print(f"motor instalado y encendido en {time.time() - inicio:.0f} s", flush=True)
    time.sleep(12)
    foto("22-esperando")
    ImageGrab.grab().save(CAPTURAS / "23-escritorio.png")
    m = medir("motor real encendido, sin cuenta")
    comprobar(not ventanas_de(motor()), "el motor no abre ninguna ventana")
    comprobar(m["motor"] < 15, f"el motor en reposo ocupa {m['motor']} MB")
    print((datos / "soloist" / "motor.log").read_text(errors="replace")[:3000], flush=True)
    cerrar()
    registro = datos / "registro.txt"
    print("registro:", registro.read_text(encoding="utf-8") if registro.exists() else "vacío", flush=True)
    ENTORNO = antes


PASOS = {"recorrido": recorrido, "lastre": con_lastre, "real": de_verdad}


def main():
    global A, BASE, ENTORNO, CAPTURAS, RESULTADOS, SIN_REVISAR
    p = argparse.ArgumentParser()
    p.add_argument("--app", type=Path, required=True)
    p.add_argument("--motor", type=Path, required=True)
    p.add_argument("--salida", type=Path, default=Path("medicion"))
    p.add_argument("--puerto", type=int, default=8900)
    p.add_argument("--tls", nargs=2, default=[])
    p.add_argument("--pausa", action="store_true")
    p.add_argument("--pasos", default="recorrido,lastre")
    A = p.parse_args()
    import ssl

    SIN_REVISAR = ssl._create_unverified_context() if A.tls else None
    BASE = f"{'https' if A.tls else 'http'}://127.0.0.1:{A.puerto}"
    salida = A.salida.resolve()
    CAPTURAS, RESULTADOS = salida / "capturas", {"comprobaciones": []}
    ENTORNO = os.environ | {
        "CHINCOL_SIMULACION": BASE,
        "CHINCOL_MOTOR": str(A.motor.resolve()),
        "CHINCOL_DATOS": str(salida / "datos"),
    }
    (salida / "datos").mkdir(parents=True, exist_ok=True)
    orden = [sys.executable, "-B", "spotify.py", "--puerto", str(A.puerto), "--sin-emparejar"]
    orden += ["--tls", *(str(Path(t).resolve()) for t in A.tls)] if A.tls else []
    servidor = subprocess.Popen(orden, cwd=AQUI / "simulador")
    try:
        time.sleep(2)
        for paso in A.pasos.split(","):
            print(f"--- {paso}", flush=True)
            PASOS[paso]()
    finally:
        servidor.kill()
        registro = salida / "datos" / "registro.txt"
        if registro.exists():
            print("--- registro de la app\n" + registro.read_text(encoding="utf-8"), flush=True)
        (salida / "resultados.json").write_text(json.dumps(RESULTADOS, ensure_ascii=False, indent=1), encoding="utf-8")
    if any(not bien for bien, _ in RESULTADOS["comprobaciones"]):
        raise SystemExit("Hay comprobaciones que fallaron")


if __name__ == "__main__":
    main()
