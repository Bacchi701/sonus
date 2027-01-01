"""Usa Sonus como lo haría una persona, en un Windows real, y mide la RAM de los tres casos.

Necesita la app compilada con `--features simulacion`, el motor de `examples/soloist_simulado.rs` y
Pillow. El servidor de mentira lo abre este mismo programa. Ejemplo:

    python herramientas/medir.py --app target/…/Sonus.exe --motor target/…/soloist_simulado.exe

Con `--pausa` espera los 10 minutos de verdad para medir el tercer caso. Con `--rapido` no espera a que
la memoria se asiente: sirve para revisar que todo funcione, no para medir.
"""

import argparse
import ctypes
import json
import os
import shutil
import socket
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

VENTANA, OCULTA = "Sonus.Ventana", "Sonus.Oculta"
WM_CLOSE, WM_KEYDOWN, WM_CHAR, WM_MOUSEMOVE, WM_BANDEJA = 0x10, 0x100, 0x102, 0x200, 0x8002
WM_CONTEXTMENU, WM_CANCELMODE = 0x7B, 0x1F
WM_POWERBROADCAST, SUSPENDER, VOLVER = 0x218, 4, 18
ABAJO, ARRIBA, DOBLE, RUEDA = 0x201, 0x202, 0x203, 0x20A
RETORNO, ESCAPE, DERECHA, BAJAR = 0x0D, 0x1B, 0x27, 0x28

# Dónde está cada cosa con la ventana en 980 × 700.
BUSCADOR, LISTAS, ALBUMES, ARTISTAS = (134, 30), (43, 77), (114, 77), (193, 77)
REPRODUCIR, SIGUIENTE, BARRA = (490, 656), (543, 656), (700, 620)
fila = lambda i: (150, 130 + 57 * i)
cancion = lambda i: (640, 194 + 52 * i)
# Con la lista bajada hasta el final: la última canción, las que se ofrecen y el botón que las cambia.
ULTIMA, OTRAS = (640, 226), (891, 292)
agregar = lambda i: (891, 362 + 52 * i)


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


def nacio(id_):
    """Cuándo empezó un proceso, o cero si ya no está."""
    tiempos = [w.FILETIME() for _ in range(4)]
    p = k.OpenProcess(0x1000, False, id_)
    k.GetProcessTimes(w.HANDLE(p), *map(ctypes.byref, tiempos))
    k.CloseHandle(w.HANDLE(p))
    return (tiempos[0].dwHighDateTime << 32) + tiempos[0].dwLowDateTime


def memoria(id_):
    p = k.OpenProcess(0x1000 | 0x400 | 0x10, False, id_)
    if not p:
        return None
    c = Contadores(cb=ctypes.sizeof(Contadores))
    bien = ps.GetProcessMemoryInfo(p, ctypes.byref(c), c.cb)
    k.CloseHandle(p)
    return {"privada": c.privada / MB, "total": c.total / MB, "reservada": c.reservada / MB} if bien else None


def asentar(segundos):
    time.sleep(1 if A.rapido else segundos)


def procesador():
    """Lo que ha trabajado la app, en milisegundos."""
    tiempos = [w.FILETIME() for _ in range(4)]
    p = k.OpenProcess(0x1000, False, APP.pid)
    k.GetProcessTimes(w.HANDLE(p), *map(ctypes.byref, tiempos))
    k.CloseHandle(p)
    return sum((t.dwHighDateTime << 32) + t.dwLowDateTime for t in tiempos[2:]) / 1e4


def esfuerzo():
    """Cuánto trabaja la app al usarla. `medir_linux.py` hace lo mismo en Linux, para poder comparar."""
    r = RESULTADOS["procesador"]

    def apuntar(x, y):
        # Con mensajes no basta: Windows avisa enseguida que el puntero de verdad está en otra parte.
        p = w.POINT(x, y)
        u.ClientToScreen(ventana(), ctypes.byref(p))
        u.SetCursorPos(p.x, p.y)
        time.sleep(0.08)

    apuntar(700, 400)
    antes = procesador()
    rueda(700, 400, -60)
    rueda(700, 400, 60)
    time.sleep(0.5)
    r["ms por paso de la rueda"] = (procesador() - antes) / 120
    antes = procesador()
    for i in range(60):
        apuntar(700, cancion(i * 3 % 7)[1])
    time.sleep(0.5)
    r["ms por fila que cruza el puntero"] = (procesador() - antes) / 60
    u.SetCursorPos(5, 5)
    print("procesador: " + ", ".join(f"{v:.2f} {c}" for c, v in r.items()), flush=True)


def medir(etiqueta, segundos=6):
    """Muestras de un segundo de la app y de todo lo que cuelga de ella."""
    segundos = 1 if A.rapido else segundos
    muestras, vistos = [], {}
    for _ in range(segundos):
        arbol, suma = {APP.pid}, {"app": 0.0, "motor": 0.0, "app_total": 0.0, "app_reservada": 0.0}
        # Windows reutiliza los números: uno más viejo que la app es hijo de otro que ya terminó.
        desde = nacio(APP.pid)
        todos = list(procesos())
        for _ in range(3):
            arbol |= {id_ for id_, padre, _, _ in todos if padre in arbol and nacio(id_) >= desde}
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
    print(
        f"{etiqueta}: app {r['app']} MB, lo demás {r['motor']} MB. "
        f"La app con lo compartido: {r['app_total']} MB; pedida: {r['app_reservada']} MB.  {vistos}",
        flush=True,
    )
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


def foto(nombre, con_borde=False, sin_tocar=False):
    CAPTURAS.mkdir(parents=True, exist_ok=True)
    h, r = ventana(), w.RECT()
    if not h:
        ImageGrab.grab().save(CAPTURAS / f"{nombre}.png")
        return
    if not sin_tocar:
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


class Abierta:
    """Una app que no abrió este programa: la copia instalada, que la abre la que se descargó."""

    def __init__(self, clase=VENTANA):
        id_ = w.DWORD()
        u.GetWindowThreadProcessId(w.HWND(u.FindWindowW(clase, None)), ctypes.byref(id_))
        self.pid, self.proceso = id_.value, k.OpenProcess(0x100000 | 0x1000, False, id_.value)

    def exe(self):
        ruta, largo = ctypes.create_unicode_buffer(600), w.DWORD(600)
        k.QueryFullProcessImageNameW(w.HANDLE(self.proceso), 0, ruta, ctypes.byref(largo))
        return Path(ruta.value)

    def wait(self, segundos):
        codigo = w.DWORD()
        k.WaitForSingleObject(w.HANDLE(self.proceso), int(segundos * 1000))
        k.GetExitCodeProcess(w.HANDLE(self.proceso), ctypes.byref(codigo))
        return codigo.value


def abrir(*argumentos, exe=None, **entorno):
    global APP
    APP = subprocess.Popen([str(exe or A.app.resolve()), *argumentos], env=ENTORNO | entorno)
    if argumentos:
        esperar(lambda: u.FindWindowW(OCULTA, None), 15, "la app")
        return
    esperar(ventana, 15, "la ventana")
    u.SetWindowPos(ventana(), None, 20, 20, 0, 0, 0x15)


def teclear(teclas, espera=3):
    """En lo que tenga el foco, como desde el teclado."""
    for tecla in teclas:
        u.keybd_event(ord(tecla), 0, 0, 0)
        u.keybd_event(ord(tecla), 0, 2, 0)
        time.sleep(0.1)
    time.sleep(espera)


def tecla_multimedia():
    u.keybd_event(0xB3, 0, 0, 0)
    u.keybd_event(0xB3, 0, 2, 0)


def cerrar():
    """Pide salir del todo, como desde el menú de la bandeja."""
    u.PostMessageW(u.FindWindowW(OCULTA, None), WM_CLOSE, 0, 0)
    codigo = APP.wait(15)
    # Windows sigue desarmando los procesos un momento después de cerrarlos.
    quedan, inicio = True, time.time()
    while quedan and time.time() - inicio < 5:
        quedan = [f"{exe} {id_} ({hilos} hilos)" for id_, _, exe, hilos in procesos() if "soloist" in exe.lower()]
        time.sleep(0.05)
    demora = f"en {time.time() - inicio:.1f} s"
    comprobar(codigo == 0 and not quedan, f"sale limpio {demora} (código {codigo}, quedan {quedan})")


def control(ruta):
    with urllib.request.urlopen(f"{BASE}/control/{ruta}", timeout=10, context=SIN_REVISAR) as r:
        return json.load(r)


def comprobar(bien, que):
    print(("bien: " if bien else "FALLA: ") + que, flush=True)
    RESULTADOS["comprobaciones"].append([bool(bien), que])


# ---- El recorrido ------------------------------------------------------------------------------


def preparar():
    foto("1-conectar")
    clic(560, 288)
    escribir("0123456789abcdef0123456789abcdef")
    # Cuando pide la clave, el campo queda vacío y es el del segundo paso.
    esperar(lambda: any("/api/token" in p for p in control("pedidos")), motivo="el inicio de sesión")
    time.sleep(1.5)
    foto("2-instalar")
    clic(560, 258)
    escribir("clave-de-prueba-1234567890")
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    time.sleep(1)
    foto("3-emparejar")
    control("emparejar")
    time.sleep(2.5)
    foto("4-lista")


def usar():
    """Recorre lo que más memoria pide: listas largas, carátulas, búsquedas y fichas."""
    doble(*cancion(3))
    m = control("motor")
    comprobar(m["estado"] == "playing" and m["indice"] == 3, f"suena la canción elegida ({m['pista']})")
    antes = control("motor")["posicion"]
    clic(400, 616)
    m = control("motor")
    comprobar(64_000 < m["posicion"] < 69_000, f"un clic en la barra salta a ese punto (de {antes} a {m['posicion']} ms)")
    raton(*cancion(0))
    time.sleep(0.4)
    foto("5-sonando", True)
    clic(92, 616)
    rueda(700, 500, -120)
    time.sleep(1)
    rueda(150, 500, -14)
    time.sleep(0.8)
    foto("6-listas")
    rueda(150, 500, 30)
    for i in range(1, 5):
        clic(*fila(i), 1.0)
        rueda(700, 500, -25)
        time.sleep(0.6)
    clic(*BUSCADOR, 0.4)
    escribir("viento", intro=False)
    time.sleep(1.8)
    foto("7-buscar", True)
    rueda(700, 500, -20)
    clic(*ALBUMES, 1.2)
    clic(*fila(2), 1.2)
    foto("8-album")
    clic(*ARTISTAS, 1.2)
    clic(*fila(1), 1.5)
    foto("9-artista")


def teclas():
    antes = control("motor")["estado"]
    tecla_multimedia()
    time.sleep(0.8)
    comprobar(control("motor")["estado"] != antes, "la tecla multimedia pausa y sigue")
    if control("motor")["estado"] != "playing":
        u.PostMessageW(ventana(), WM_KEYDOWN, 0x20, 1)
        time.sleep(0.8)
        comprobar(control("motor")["estado"] == "playing", "la barra espaciadora sigue la canción")


def con_menu(nombre):
    """Abre el menú de una canción, lo retrata y lo cierra."""
    p = w.POINT(*cancion(4))
    u.ClientToScreen(ventana(), ctypes.byref(p))
    u.PostMessageW(ventana(), WM_CONTEXTMENU, ventana(), (p.y << 16) | p.x)
    time.sleep(1)
    foto(nombre, sin_tocar=True)
    u.PostMessageW(ventana(), WM_CANCELMODE, 0, 0)
    time.sleep(0.4)


def en_oscuro():
    """Windows cambia a colores oscuros y la app lo sigue sin reiniciarse."""
    import winreg

    ruta = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, ruta) as llave:
        winreg.SetValueEx(llave, "AppsUseLightTheme", 0, winreg.REG_DWORD, 0)
        u.SendMessageW(u.FindWindowW(OCULTA, None), 0x1A, 0, 0)
        time.sleep(0.6)
        foto("11-oscuro", True)
        con_menu("12-menu-oscuro")
        winreg.SetValueEx(llave, "AppsUseLightTheme", 0, winreg.REG_DWORD, 1)
        u.SendMessageW(u.FindWindowW(OCULTA, None), 0x1A, 0, 0)
        time.sleep(0.6)


def recorrido():
    abrir()
    preparar()
    revisar_puerto(CAPTURAS.parent / "datos" / "soloist" / "datos")
    usar()
    clic(*LISTAS)
    clic(*fila(1), 1.2)
    con_menu("10-menu")
    en_oscuro()
    # El nombre de un botón solo aparece con el puntero de verdad encima.
    p = w.POINT(*SIGUIENTE)
    u.ClientToScreen(ventana(), ctypes.byref(p))
    u.SetCursorPos(p.x, p.y)
    time.sleep(1.2)
    foto("13-nombre-de-boton", sin_tocar=True)
    p = w.POINT(*BARRA)
    u.ClientToScreen(ventana(), ctypes.byref(p))
    u.SetCursorPos(p.x, p.y)
    time.sleep(0.6)
    foto("13-tiempo-en-la-barra", sin_tocar=True)
    u.SetCursorPos(5, 5)
    clic(244, 592)
    foto("13-ajustes")
    clic(100, 592)
    foto("13-consumo")
    clic(*fila(1), 1.2)
    tamano(1400, 780)
    foto("14-ancha")
    tamano(440, 640)
    foto("14-angosta")
    tamano(980, 700)
    teclas()
    medir("ventana, recién usada")
    antes, inicio = procesador(), time.time()
    asentar(45)
    RESULTADOS["procesador"] = {"ms por segundo, quieta": (procesador() - antes) / (time.time() - inicio)}
    medir("1. ventana abierta, con música")
    foto("15-quieta")
    esfuerzo()
    u.PostMessageW(ventana(), WM_CLOSE, 0, 0)
    esperar(lambda: not ventana(), motivo="que se cierre la ventana")
    time.sleep(2)
    foto("16-bandeja")
    medir("bandeja, recién cerrada")
    asentar(30)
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
    foto("17-de-vuelta")
    if A.pausa:
        clic(*REPRODUCIR, 4)
        m = control("motor")
        comprobar(m["estado"] == "playing" and m["posicion"] > 20_000, f"retoma donde iba ({m['posicion']} ms)")
    cerrar()


def con_windows():
    """Parte con el equipo, sin ventana. La tecla del teclado basta para que siga la música."""
    abrir("--bandeja")
    asentar(8)
    m = medir("recién iniciada en la bandeja")
    comprobar(not ventana() and m["motor"] == 0, "parte sin ventana y sin motor")
    tecla_multimedia()
    esperar(lambda: control("motor")["estado"] == "playing", 15, "que siga la música")
    m = control("motor")
    comprobar(True, f"la tecla retoma la canción ({m['pista']}, {m['posicion']} ms)")
    asentar(30)
    medir("iniciada en la bandeja, con música")
    # Suspender el equipo, tal como lo avisa Windows a todos los programas.
    oculta = u.FindWindowW(OCULTA, None)
    u.SendMessageW(oculta, WM_POWERBROADCAST, SUSPENDER, 0)
    esperar(lambda: control("motor")["estado"] == "paused", 2, "que se pause")
    antes = control("motor")["posicion"]
    u.SendMessageW(oculta, WM_POWERBROADCAST, VOLVER, 0)
    time.sleep(1.5)
    m = control("motor")
    comprobar(m["estado"] == "paused" and m["posicion"] == antes, "al suspender se pausa, y al volver no parte sola")
    tecla_multimedia()
    esperar(lambda: control("motor")["estado"] == "playing", 5, "que siga la música")
    m = control("motor")
    comprobar(antes <= m["posicion"] < antes + 3000, f"sigue en el mismo punto ({antes} ms, ahora {m['posicion']} ms)")
    cerrar()


def con_celular():
    """La cuenta suena en el celular: Sonus lo muestra, no se mete, y la trae cuando se lo piden."""
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    time.sleep(1)
    control("celular")
    time.sleep(1.5)
    foto("18-en-el-celular")
    u.keybd_event(0xB2, 0, 0, 0)
    u.keybd_event(0xB2, 0, 2, 0)
    rueda(*BARRA, -2)
    time.sleep(1)
    m = control("motor")
    bien = m["estado"] == "playing" and not m["aqui"] and not m["molestias"]
    comprobar(bien, f"lo que suena en el celular sigue igual (órdenes: {m['molestias']})")
    antes = m["posicion"]
    clic(*REPRODUCIR, 0.1)
    esperar(lambda: control("motor")["aqui"], 8, "que la música pase del celular")
    time.sleep(1)
    m = control("motor")
    seguido = antes < m["posicion"] < antes + 8000
    comprobar(m["estado"] == "playing" and seguido, f"la música pasa del celular sin volver a empezar ({m['posicion']} ms)")
    foto("19-traida")
    cerrar()


def con_cortes():
    """Se corta internet con música: la app lo dice, vuelve a intentarlo sola y sigue donde iba."""
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    clic(*REPRODUCIR, 0.1)
    esperar(lambda: control("motor")["posicion"] > 6000, 20, "que suene un poco")
    antes = control("motor")
    control("internet?si=0")
    esperar(lambda: not control("motor")["conectado"], 12, "que se apague el motor")
    time.sleep(0.6)
    foto("20-sin-internet")
    control("internet?si=1")
    esperar(lambda: control("motor")["estado"] == "playing", 25, "que vuelva la música")
    m = control("motor")
    bien = m["uri"] == antes["uri"] and abs(m["posicion"] - antes["posicion"]) < 5000
    comprobar(bien, f"al volver internet sigue donde iba ({antes['posicion']} ms, ahora {m['posicion']} ms)")
    cerrar()


def elegir(donde, *teclas):
    """Abre el menú de lo que hay en ese lugar y lo recorre con el teclado. El último Intro elige."""
    p = w.POINT(*donde)
    u.ClientToScreen(ventana(), ctypes.byref(p))
    u.PostMessageW(ventana(), WM_CONTEXTMENU, ventana(), (p.y << 16) | p.x)
    time.sleep(0.6)
    for t in teclas:
        if t == "foto":
            foto("33-submenu", sin_tocar=True)
            continue
        u.PostMessageW(ventana(), WM_KEYDOWN, t, 1)
        time.sleep(0.15)
    u.PostMessageW(ventana(), WM_KEYDOWN, RETORNO, 1)


def columna():
    """Las playlists que muestra Sonus, según la copia que deja en el disco para la próxima vez."""
    return (CAPTURAS.parent / "datos/cache/listas.json").read_text(encoding="utf-8")


def al_final():
    """Al final de una playlist propia se ofrecen canciones para agregarle."""
    clic(*LISTAS)
    clic(*fila(2), 1.2)
    playlist = lambda: control("listas")[1]["canciones"]
    buscadas = lambda: sum("/v1/search" in p for p in control("pedidos"))
    antes = playlist()
    control("olvidar-pedidos")
    time.sleep(0.5)
    comprobar(buscadas() == 0, "mientras no se ve el final de la playlist no se busca nada para agregarle")
    rueda(640, 400, -60)
    time.sleep(1.5)
    comprobar(buscadas() == 3, f"al llegar al final busca más canciones de tres de sus artistas ({buscadas()})")
    foto("42-para-agregar")
    clic(*agregar(0))
    esperar(lambda: len(playlist()) == len(antes) + 1, 5, "que se agregue")
    agregada = playlist()[-1]
    comprobar(agregada["uri"] not in {p["uri"] for p in antes}, f"agrega una que no estaba ({agregada['name']})")
    time.sleep(1)
    clic(*OTRAS, 1.2)
    foto("43-otras-para-agregar")

    # La playlist termina y Spotify sigue solo.
    control("autoplay?si=1")
    doble(*ULTIMA)
    esperar(lambda: control("motor")["uri"] == agregada["uri"], 5, "la última de la playlist")
    control("orden?command=seek&position_ms=9999999")
    esperar(lambda: control("motor")["uri"] != agregada["uri"], 5, "la que sigue")
    time.sleep(1.5)
    foto("44-las-de-spotify")
    clic(*agregar(0))
    esperar(lambda: len(playlist()) == len(antes) + 2, 5, "que se agregue")
    nueva = playlist()[-1]
    comprobar(nueva["artistas"][0] == agregada["artistas"][0], f"después ofrece las que eligió Spotify ({nueva['name']})")
    control("olvidar-pedidos")
    for _ in range(4):
        clic(*OTRAS, 0.6)
    comprobar(buscadas() > 0, f"cuando se acaban las de Spotify sigue con las de los artistas ({buscadas()} búsquedas)")
    time.sleep(0.6)
    foto("45-despues-de-las-de-spotify")
    control("autoplay?si=0")


def en_menu():
    """Las opciones del clic derecho que cambian la cuenta, y lo que sigue después de una canción sola."""
    ajustes = CAPTURAS.parent / "datos" / "ajustes.json"
    # Como quien entró antes de que Sonus pidiera permiso para cambiar playlists.
    ajustes.write_text(json.dumps(json.loads(ajustes.read_text(encoding="utf-8")) | {"cambia_listas": False}), encoding="utf-8")
    control("permisos?son=user-library-modify")
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    tamano(980, 700)
    clic(*LISTAS)
    clic(*fila(2), 1.2)
    control("olvidar-pedidos")
    canciones, cuantas = control("listas")[1]["canciones"], len(control("listas"))
    nueva = lambda: control("listas")[0]
    # Abajo cinco veces es «Agregar a una playlist». A la derecha queda en «Nueva playlist».
    a_playlist = [BAJAR] * 5 + [DERECHA]
    elegir(cancion(1), *a_playlist, "foto")
    time.sleep(0.5)
    foto("34-como-se-llama")
    comprobar(len(control("listas")) == cuantas, "antes de crear una playlist pregunta cómo se llama")
    escribir("Domingo de asado")
    esperar(lambda: nueva()["canciones"] == [canciones[1]], 10, "la playlist nueva")
    comprobar(nueva()["nombre"] == "Domingo de asado", f"crea una playlist con la canción ({nueva()['nombre']})")
    permisos = [p for p in control("pedidos") if "/authorize" in p]
    comprobar(len(permisos) == 1, f"pide una vez el permiso que faltaba ({len(permisos)})")
    time.sleep(0.8)
    foto("35-playlist-nueva")
    elegir(cancion(2), *a_playlist, BAJAR)
    esperar(lambda: nueva()["canciones"] == canciones[1:3], 5, "que se agregue")
    comprobar(True, "agrega otra a la playlist elegida")
    clic(*fila(1), 1.2)
    elegir(cancion(0), *[BAJAR] * 6)
    esperar(lambda: nueva()["canciones"] == [canciones[2]], 5, "que se quite")
    comprobar(True, "quita una de la playlist abierta")
    time.sleep(1)
    foto("36-sin-la-quitada")
    antes = canciones[2]["uri"] in control("gustan")
    elegir(cancion(0), *[BAJAR] * 4)
    esperar(lambda: (canciones[2]["uri"] in control("gustan")) != antes, 5, "que se guarde")
    comprobar(True, f"la opción de guardar sabía si ya estaba guardada (antes: {antes})")

    # Con Spotify lento se nota si la ventana lo espera.
    control("demora?s=3")
    elegir(fila(1), *[BAJAR] * 3)
    time.sleep(0.5)
    foto("37-cambiar-nombre")
    escribir("Asado del domingo")
    esperar(lambda: "Asado del domingo" in columna(), 2, "el nombre nuevo")
    comprobar(nueva()["nombre"] == "Domingo de asado", "el nombre nuevo se ve sin esperar a Spotify")
    foto("38-nombre-nuevo")
    esperar(lambda: nueva()["nombre"] == "Asado del domingo", 8, "que Spotify lo cambie")
    control("demora?s=0.03")
    elegir(fila(1), *[BAJAR] * 4)
    time.sleep(0.5)
    foto("39-eliminar")
    comprobar(len(control("listas")) == cuantas + 1, "antes de eliminar una playlist pregunta")
    u.PostMessageW(ventana(), WM_KEYDOWN, RETORNO, 1)
    esperar(lambda: len(control("listas")) == cuantas, 5, "que se elimine")
    time.sleep(0.8)
    foto("40-eliminada")
    comprobar("Asado del domingo" not in columna(), "la playlist eliminada desaparece de la columna")

    # Una canción del buscador, y lo que Spotify pone después.
    clic(*BUSCADOR, 0.4)
    escribir("viento", intro=False)
    time.sleep(1.8)
    doble(*cancion(0))
    sola = control("motor")
    comprobar(sola["estado"] == "playing" and not sola["contexto"], f"la canción buscada suena sola ({sola['pista']})")
    clic(*SIGUIENTE, 0.3)
    esperar(lambda: control("motor")["uri"] != sola["uri"], 6, "una parecida")
    esperar(lambda: control("motor")["estado"] == "playing", 3, "que suene")
    m = control("motor")
    comprobar(m["posicion"] < 3000, f"después sigue una parecida ({m['pista']})")
    clic(*LISTAS)
    clic(*fila(3), 1.2)
    canciones = control("listas")[2]["canciones"]
    elegir(cancion(1), *[BAJAR] * 2)
    esperar(lambda: control("motor")["uri"] == canciones[1]["uri"], 5, "que suene la elegida")
    comprobar(not control("motor")["contexto"], "Descubrir parecidas la saca de su playlist")
    al_final()
    cerrar()


def con_lastre():
    """El motor pide 150 MB y Windows no le deja pasar del límite."""
    abrir(SONUS_LASTRE_MB="150")
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    time.sleep(4)
    m = medir("motor que quiere 150 MB")
    comprobar(m["motor"] <= 57, f"Windows respeta el límite del motor ({m['motor']} MB)")
    cerrar()


def al_tocar():
    """Con cada orden el motor vuelve a ocupar 24 MB, y un momento después Sonus se los pide de vuelta."""
    abrir(SONUS_LASTRE_POR_ORDEN_MB="24")
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    clic(*REPRODUCIR)
    esperar(lambda: control("motor")["estado"] == "playing", 10, "la música")
    # También se los pide por abrir la ventana y por empezar la canción. Aquí solo interesa el volumen.
    time.sleep(25)
    rueda(*BARRA, 1)
    time.sleep(1)
    tocado = medir("motor, al cambiar el volumen", 1)["motor"]
    time.sleep(6)
    despues = medir("motor, un momento después", 1)["motor"]
    comprobar(tocado > 20 and despues < 5, f"el motor devuelve lo que usó para obedecer (de {tocado} a {despues} MB)")
    cerrar()


def desconectar(fotos=False):
    tamano(1180, 780)
    clic(590, 736, 2.5)
    clic(298, 672, 1)
    clic(780, 526)
    if fotos:
        foto("21-confirmar")
    clic(780, 526, 3)
    if fotos:
        foto("22-borrado")


def dejar_otra(carpeta):
    """La carpeta con el otro nombre de la app, con un permiso y una clave que quedaron de antes."""
    for r in ("ajustes.json", "sesion.bin", "registro.txt", "cache/listas.json", "soloist/datos/credentials/api_key"):
        (carpeta / r).parent.mkdir(parents=True, exist_ok=True)
        (carpeta / r).write_text("{}")


def borrar():
    """Con la música sonando, borra todo y revisa que en el disco no quede nada de la persona."""
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    desconectar(fotos=True)
    datos = CAPTURAS.parent / "datos"
    quedan = sorted(str(r.relative_to(datos)) for r in datos.rglob("*") if r.is_file())
    comprobar(quedan == ["ajustes.json"], f"al desconectar se borra todo (quedan {quedan})")
    ajustes = json.loads((datos / "ajustes.json").read_text(encoding="utf-8"))
    comprobar(not ajustes["id_cliente"] and "retorno" not in ajustes, "los ajustes olvidan la cuenta y la canción")
    cerrar()


def mudanza():
    """Quien usaba la app cuando se llamaba Chincol abre Sonus y sigue igual, sin configurar nada."""
    import winreg

    global ENTORNO
    antes, perfil = ENTORNO, CAPTURAS.parent / "perfil-chincol"
    shutil.copytree(CAPTURAS.parent / "datos", perfil / "Chincol")
    ENTORNO = {c: v for c, v in antes.items() if c != "SONUS_DATOS"} | {"LOCALAPPDATA": str(perfil)}
    llave = winreg.CreateKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run")
    winreg.SetValueEx(llave, "Chincol", 0, winreg.REG_SZ, r'"C:\antes\Chincol.exe" --bandeja')
    vieja = subprocess.Popen([sys.executable, "-B", "chincol.py"], cwd=AQUI / "simulador")
    esperar(lambda: u.FindWindowW("Chincol.Oculta", None), motivo="la versión anterior")
    abrir()
    comprobar(vieja.poll() == 0, f"la versión anterior se cierra sola (código {vieja.poll()})")
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    time.sleep(1.5)
    foto("27-viene-de-chincol")
    comprobar(not (perfil / "Sonus").exists(), "conserva la carpeta que ya tenía")
    doble(*cancion(2))
    comprobar(control("motor")["estado"] == "playing", "abre lista para usar, con su biblioteca")
    inicio = {n: v for n, v, _ in (winreg.EnumValue(llave, i) for i in range(winreg.QueryInfoKey(llave)[1]))}
    bien = "Chincol" not in inicio and inicio.get("Sonus") == f'"{A.app.resolve()}" --bandeja'
    comprobar(bien, f"parte con Windows la nueva y no la anterior ({inicio})")
    otra = perfil / "Sonus"
    dejar_otra(otra)
    desconectar()
    quedan = [str(r) for r in (perfil / "Chincol/sesion.bin", perfil / "Chincol/cache", otra) if r.exists()]
    comprobar(not quedan, f"al desconectar se borra también la carpeta con el otro nombre (quedan {quedan})")
    cerrar()
    if "Sonus" in inicio:
        winreg.DeleteValue(llave, "Sonus")
    ENTORNO = antes


def powershell(orden):
    r = subprocess.run(["powershell", "-NoProfile", "-Command", orden], capture_output=True, text=True, timeout=120)
    return r.stdout.strip()


def ficha():
    """Lo que Windows sabe de la app en Aplicaciones instaladas."""
    import winreg

    try:
        llave = winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sonus")
    except OSError:
        return None
    return {n: v for n, v, _ in (winreg.EnumValue(llave, i) for i in range(winreg.QueryInfoKey(llave)[1]))}


def instalacion():
    """Quien la usaba desde Descargas abre la nueva: queda instalada, sigue igual, y se puede desinstalar."""
    import winreg

    global ENTORNO, APP
    antes, perfil = ENTORNO, CAPTURAS.parent / "perfil-instalada"
    datos, instalada = perfil / "Chincol", perfil / "Programs" / "Sonus" / "Sonus.exe"
    acceso = Path(os.environ["APPDATA"]) / r"Microsoft\Windows\Start Menu\Programs\Sonus.lnk"
    shutil.copytree(CAPTURAS.parent / "datos", datos)
    ENTORNO = {c: v for c, v in antes.items() if c != "SONUS_DATOS"} | {"LOCALAPPDATA": str(perfil)}
    inicio = winreg.CreateKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run")
    winreg.SetValueEx(inicio, "Sonus", 0, winreg.REG_SZ, f'"{A.app.resolve()}" --bandeja')
    abrir()
    suelta = APP
    esperar(lambda: control("motor")["conectado"], 30, "el motor")

    descargada = subprocess.Popen([str(A.app.resolve())], env=ENTORNO | {"SONUS_INSTALAR": "1"})
    comprobar(descargada.wait(30) == 0 and suelta.wait(5) == 0, "la descargada cierra la anterior y se retira")
    esperar(ventana, 15, "la ventana de la instalada")
    APP = Abierta()
    u.SetWindowPos(ventana(), None, 20, 20, 0, 0, 0x15)
    time.sleep(1)
    foto("28-instalada")
    comprobar(APP.exe() == instalada, f"queda abierta la instalada ({APP.exe()})")
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    valor = winreg.QueryValueEx(inicio, "Sonus")[0]
    comprobar(valor == f'"{instalada}" --bandeja', f"el inicio con Windows pasa a la instalada ({valor})")
    destino = powershell(f"(New-Object -ComObject WScript.Shell).CreateShortcut('{acceso}').TargetPath")
    comprobar(destino == str(instalada), f"el menú Inicio abre la instalada ({destino})")
    f = ficha()
    print("ficha:", json.dumps(f, ensure_ascii=False), flush=True)
    comprobar(f and f["DisplayName"] == "Sonus" and f["DisplayIcon"] == str(instalada), "aparece en Aplicaciones instaladas")
    os.startfile("ms-settings:appsfeatures")
    time.sleep(12)
    u.SetCursorPos(555, 160)
    u.mouse_event(2, 0, 0, 0, 0)
    u.mouse_event(4, 0, 0, 0, 0)
    teclear("SONUS")
    ImageGrab.grab().save(CAPTURAS / "29-aplicaciones.png")
    teclear("\x5b", 2)
    teclear("SONUS", 6)
    ImageGrab.grab().save(CAPTURAS / "30-menu-inicio.png")
    teclear("\x1b\x1b")
    print("en el menú Inicio:", powershell("Get-StartApps | Where-Object Name -eq 'Sonus' | Format-List"), flush=True)

    # Abrir otra vez el archivo descargado no reinicia nada.
    antes_id = APP.pid
    codigo = subprocess.run([str(A.app.resolve())], env=ENTORNO | {"SONUS_INSTALAR": "1"}, timeout=30).returncode
    time.sleep(1)
    comprobar(codigo == 0 and Abierta().pid == antes_id, "abrir de nuevo la descargada solo muestra la que ya está")

    otra = perfil / "Sonus"
    dejar_otra(otra)
    subprocess.run(f["QuietUninstallString"], env=ENTORNO, timeout=60)
    comprobar(APP.wait(1) == 0 and not ventana(), "desinstalar cierra la app")
    quedan = [str(r) for r in (instalada.parent, datos, otra, acceso) if r.exists()] + ([ficha()] if ficha() else [])
    en_inicio = [winreg.EnumValue(inicio, i)[0] for i in range(winreg.QueryInfoKey(inicio)[1])]
    comprobar(not quedan and "Sonus" not in en_inicio, f"desinstalar no deja nada (quedan {quedan}, al iniciar {en_inicio})")
    ENTORNO = antes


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


def respuesta_a_una_pagina(direccion, puerto):
    """Qué contesta el motor si quien llama es una página web. El navegador siempre dice de dónde viene."""
    pedido = (
        f"GET / HTTP/1.1\r\nHost: {direccion}:{puerto}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
        "Origin: https://example.com\r\nSec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    )
    try:
        with socket.create_connection((direccion, puerto), 5) as s:
            s.sendall(pedido.encode())
            return s.recv(200).split(b"\r\n")[0].decode(errors="replace")
    except OSError as e:
        return f"nadie contesta ({type(e).__name__})"


def revisar_puerto(datos):
    """El puerto del motor no se puede encontrar probando los de 127.0.0.1."""
    direccion, puerto = ((datos / n).read_text().strip() for n in ("ws.addr", "ws.port"))
    print(f"a una página que supiera la dirección, el motor le contesta: {respuesta_a_una_pagina(direccion, int(puerto))}")
    contesta = respuesta_a_una_pagina("127.0.0.1", int(puerto))
    comprobar(direccion != "127.0.0.1" and contesta.startswith("nadie"), f"en 127.0.0.1 {contesta}")


def de_verdad():
    """Sin nada de mentira: descarga el motor de Spotify, revisa su firma y lo enciende.

    Usa la app que se publica. Sin cuenta no puede sonar.
    """
    global ENTORNO, APP
    antes, perfil = ENTORNO, CAPTURAS.parent / "perfil"
    datos = perfil / "Sonus"
    datos.mkdir(parents=True, exist_ok=True)
    (datos / "ajustes.json").write_text('{"con_biblioteca":false}')
    ENTORNO = {c: v for c, v in antes.items() if not c.startswith("SONUS_")} | {"LOCALAPPDATA": str(perfil)}
    abrir(exe=A.publicada)
    APP = Abierta()
    comprobar(APP.exe() == perfil / "Programs" / "Sonus" / "Sonus.exe", f"la que se publica se instala ({APP.exe()})")
    time.sleep(1)
    foto("23-instalar")
    escribir("clave-falsa-solo-para-probar")
    time.sleep(1.5)
    foto("24-descargando")
    inicio = time.time()
    motor = lambda: [id_ for id_, _, exe, _ in procesos() if exe.lower() == "soloist.exe"]
    esperar(lambda: len(motor()) >= 2, 120, "el motor de verdad")
    print(f"motor instalado y encendido en {time.time() - inicio:.0f} s", flush=True)
    time.sleep(12)
    foto("25-esperando")
    ImageGrab.grab().save(CAPTURAS / "26-escritorio.png")
    m = medir("motor real encendido, sin cuenta")
    comprobar(not ventanas_de(motor()), "el motor no abre ninguna ventana")
    comprobar(m["motor"] < 15, f"el motor en reposo ocupa {m['motor']} MB")
    print((datos / "soloist" / "motor.log").read_text(errors="replace")[:3000], flush=True)
    revisar_puerto(datos / "soloist" / "datos")
    cerrar()
    registro = datos / "registro.txt"
    print("registro:", registro.read_text(encoding="utf-8") if registro.exists() else "vacío", flush=True)
    subprocess.run(ficha()["QuietUninstallString"], env=ENTORNO, timeout=60)
    quedan = [str(r) for r in (perfil / "Programs" / "Sonus", datos) if r.exists()] + ([ficha()] if ficha() else [])
    comprobar(not quedan, f"la que se publica se desinstala, con el motor de verdad (quedan {quedan})")
    ENTORNO = antes


PASOS = {
    "recorrido": recorrido,
    "inicio": con_windows,
    "celular": con_celular,
    "cortes": con_cortes,
    "menu": en_menu,
    "lastre": con_lastre,
    "tocar": al_tocar,
    "mudanza": mudanza,
    "instalacion": instalacion,
    "borrar": borrar,
    "real": de_verdad,
}


def main():
    global A, BASE, ENTORNO, CAPTURAS, RESULTADOS, SIN_REVISAR
    p = argparse.ArgumentParser()
    p.add_argument("--app", type=Path, required=True)
    p.add_argument("--motor", type=Path, required=True)
    p.add_argument("--publicada", type=Path, help="la app sin simulación, para el paso real")
    p.add_argument("--salida", type=Path, default=Path("medicion"))
    p.add_argument("--puerto", type=int, default=8900)
    p.add_argument("--tls", nargs=2, default=[])
    p.add_argument("--pausa", action="store_true")
    p.add_argument("--rapido", action="store_true")
    p.add_argument("--pasos", default="recorrido,inicio,celular,cortes,menu,lastre,tocar,mudanza,instalacion,borrar")
    A = p.parse_args()
    import ssl

    SIN_REVISAR = ssl._create_unverified_context() if A.tls else None
    BASE = f"{'https' if A.tls else 'http'}://127.0.0.1:{A.puerto}"
    salida = A.salida.resolve()
    CAPTURAS, RESULTADOS = salida / "capturas", {"comprobaciones": []}
    ENTORNO = os.environ | {
        "SONUS_SIMULACION": BASE,
        "SONUS_MOTOR": str(A.motor.resolve()),
        "SONUS_DATOS": str(salida / "datos"),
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
