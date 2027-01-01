"""Usa Sonus como lo haría una persona, en un Linux real, y mide la RAM de los tres casos.

Es lo que `medir.py` hace en Windows. La pantalla es de mentira (Xvfb), pero el escritorio, el bus y el ratón son de
verdad: Sway para la ventana de Wayland, u Openbox para la de X11 con `--x11`. Ejemplo:

    /usr/bin/python3 herramientas/medir_linux.py --app target/…/Sonus --motor target/…/soloist_simulado

Los paquetes que necesita están en `.github/workflows/probar-linux.yml`. Con `--pausa` espera los 10 minutos de verdad
para medir el tercer caso. El paso `real` usa la app que se publica con el motor de Spotify y prueba los cortafuegos, y el
paso `chip` se pone en el lugar de un servicio del sistema: solo sirven en una máquina que se vaya a botar. El paso `musica`
necesita systemd y que el intercambio quede comprimido en la RAM.
"""

import argparse
import ctypes
import json
import os
import pty
import re
import select
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from base64 import b64decode, b64encode
from pathlib import Path

AQUI = Path(__file__).resolve().parent
ANCHO, ALTO = 1200, 860
DISPLAY = ":93"

# Dónde está cada cosa con la ventana en 980 × 700. Es el mismo dibujo que en Windows.
BUSCADOR, LISTAS, ALBUMES, ARTISTAS = (134, 30), (43, 77), (114, 77), (193, 77)
REPRODUCIR, SIGUIENTE, BARRA = (490, 656), (543, 656), (700, 620)
fila = lambda i: (150, 130 + 57 * i)
cancion = lambda i: (640, 194 + 52 * i)
# Con la lista bajada hasta el final: la última canción, las que se ofrecen y el botón que las cambia.
ULTIMA, OTRAS = (640, 226), (891, 292)
agregar = lambda i: (891, 362 + 52 * i)

VIGILANTE, RUTA_VIGILANTE = "org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher"
MPRIS, RUTA_MPRIS = "org.mpris.MediaPlayer2.sonus", "/org/mpris/MediaPlayer2"
# Por aquí systemd cifra lo de cada cuenta, con el chip TPM si el equipo tiene uno.
CREDENCIALES = Path("/run/systemd/io.systemd.Credentials")
DEMORA_DEL_CHIP = 4
ID = "sonus"

HIJOS = []


def lanzar(*orden, entorno=None, **mas):
    p = subprocess.Popen([str(o) for o in orden], env=entorno or ESCRITORIO, stdout=REGISTRO, stderr=REGISTRO, **mas)
    HIJOS.append(p)
    return p


def correr(*orden, plazo=60, entorno=None):
    """La salida de un programa, junto con sus errores."""
    orden = [str(o) for o in orden]
    r = subprocess.run(orden, env=entorno or ESCRITORIO, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=plazo)
    correr.codigo = r.returncode
    return r.stdout.decode(errors="replace").strip()


# ---- El escritorio -----------------------------------------------------------------------------


def levantar_escritorio():
    lanzar("Xvfb", DISPLAY, "-screen", "0", f"{ANCHO}x{ALTO}x24", "+extension", "XTEST", "-ac", "-nolisten", "tcp")
    esperar(lambda: correr("xdpyinfo") and correr.codigo == 0, motivo="la pantalla")
    lanzar("dbus-daemon", "--session", "--nofork", f"--address={ESCRITORIO['DBUS_SESSION_BUS_ADDRESS']}")
    esperar(lambda: (CORRIDA / "bus").exists(), motivo="el bus")
    if A.x11:
        lanzar("openbox")
        return time.sleep(1)
    configuracion = CORRIDA / "sway"
    # Sin borde y siempre en el mismo lugar. Alt+F4 pide cerrar, como en casi todos los escritorios.
    configuracion.write_text(
        f"output X11-1 mode {ANCHO}x{ALTO}\noutput * bg #305070 solid_color\n"
        f'for_window [app_id="{ID}"] floating enable, border none, move absolute position 20 20\n'
        "bindsym Mod1+F4 kill\n"
    )
    pantalla = {"WLR_BACKENDS": "x11", "WLR_RENDERER": "pixman", "SWAYSOCK": str(CORRIDA / "sway.sock")}
    ESCRITORIO.update(pantalla)
    lanzar("sway", "-c", configuracion)
    esperar(lambda: (CORRIDA / "wayland-1").exists(), motivo="Sway")
    time.sleep(1)


def bandeja_de_mentira():
    """El que lleva la lista de los iconos y un panel que los muestra. Corre en un proceso aparte."""
    import dbus
    import dbus.service
    from dbus.mainloop.glib import DBusGMainLoop
    from gi.repository import GLib

    DBusGMainLoop(set_as_default=True)
    propiedades = "org.freedesktop.DBus.Properties"

    class Vigilante(dbus.service.Object):
        iconos = dbus.Array([], signature="s")

        @dbus.service.method(VIGILANTE, in_signature="s", sender_keyword="quien")
        def RegisterStatusNotifierItem(self, servicio, quien):
            icono = quien + servicio if servicio.startswith("/") else servicio + "/StatusNotifierItem"
            self.iconos.append(icono)
            self.StatusNotifierItemRegistered(icono)

        @dbus.service.signal(VIGILANTE, signature="s")
        def StatusNotifierItemRegistered(self, icono):
            pass

        @dbus.service.method(propiedades, in_signature="ss", out_signature="v")
        def Get(self, _, cual):
            return self.GetAll(_)[cual]

        @dbus.service.method(propiedades, in_signature="s", out_signature="a{sv}")
        def GetAll(self, _):
            return {
                "IsStatusNotifierHostRegistered": True,
                "ProtocolVersion": dbus.Int32(0),
                "RegisteredStatusNotifierItems": self.iconos,
            }

    bus = dbus.SessionBus()
    _nombre = dbus.service.BusName(VIGILANTE, bus)
    _vigilante = Vigilante(bus, RUTA_VIGILANTE)
    GLib.MainLoop().run()


def chip_de_mentira():
    """Contesta en el lugar del servicio que cifra, con la demora de un chip lento. «Cifra» dando vuelta los bytes.

    Corre como administrador en un proceso aparte, hasta que le llega un pedido vacío.
    """
    CREDENCIALES.parent.mkdir(exist_ok=True)
    escucha = socket.socket(socket.AF_UNIX)
    escucha.bind(str(CREDENCIALES))
    CREDENCIALES.chmod(0o666)
    escucha.listen()
    while True:
        conexion, pedido = escucha.accept()[0], b""
        while not pedido.endswith(b"\0"):
            pedido += conexion.recv(4096)
        if pedido == b"\0":
            return
        pedido = json.loads(pedido[:-1])
        time.sleep(DEMORA_DEL_CHIP)
        de, a = ("data", "blob") if pedido["method"].endswith(".Encrypt") else ("blob", "data")
        datos = b64encode(b64decode(pedido["parameters"][de])[::-1]).decode()
        conexion.sendall(json.dumps({"parameters": {a: datos}}).encode() + b"\0")
        conexion.close()


def con_bandeja(si):
    """Pone o quita el panel con la bandeja."""
    global PANEL
    if PANEL:
        PANEL.kill()
        PANEL.wait()
        PANEL = None
    if si:
        PANEL = lanzar(sys.executable, __file__, "--bandeja-de-mentira")
        esperar(lambda: VIGILANTE in bus("list", "--acquired"), motivo="la bandeja")


def bus(*orden):
    direccion = f"--address={ESCRITORIO['DBUS_SESSION_BUS_ADDRESS']}"
    return correr("busctl", direccion, *(["list"] if orden[0] == "list" else orden), plazo=10)


def icono_de_la_bandeja():
    lista = bus("get-property", VIGILANTE, RUTA_VIGILANTE, VIGILANTE, "RegisteredStatusNotifierItems")
    iconos = re.findall(r'"(:[^"/]+)(/[^"]+)"', lista)
    return iconos[-1] if iconos else None


def clic_en_la_bandeja():
    quien, ruta = icono_de_la_bandeja()
    bus("call", quien, ruta, "org.kde.StatusNotifierItem", "Activate", "ii", 0, 0)


def tecla_multimedia():
    """Lo que hace el escritorio cuando se aprieta la tecla de reproducir."""
    bus("call", MPRIS, RUTA_MPRIS, "org.mpris.MediaPlayer2.Player", "PlayPause")


# ---- Manos y ojos ------------------------------------------------------------------------------


def esperar(que, plazo=20.0, motivo="algo"):
    limite = time.time() + plazo
    while time.time() < limite:
        if r := que():
            return r
        time.sleep(0.1)
    try:
        foto("se-quedo-esperando")
    finally:
        raise SystemExit(f"Se acabó el tiempo esperando {motivo}")


def imagen():
    from PIL import ImageGrab

    return ImageGrab.grab(xdisplay=DISPLAY)


def ventana():
    """Dónde está la ventana de la app: su esquina, su ancho y su alto. `None` si no tiene."""
    if not A.x11:
        nodos = [json.loads(correr("swaymsg", "-r", "-t", "get_tree"))]
        while nodos:
            n = nodos.pop()
            if n.get("app_id") == ID:
                return tuple(n["rect"][c] for c in ("x", "y", "width", "height"))
            nodos += n["nodes"] + n["floating_nodes"]
        return None
    cuales = correr("xdotool", "search", "--onlyvisible", "--class", f"^{ID}$").split()
    if not cuales:
        return None
    datos = correr("xwininfo", "-id", cuales[-1])
    claves = ("Absolute upper-left X", "Absolute upper-left Y", "Width", "Height")
    numeros = [re.search(rf"{c}:\s+(-?\d+)", datos) for c in claves]
    # Se pudo cerrar entre una pregunta y la otra.
    return tuple(int(n[1]) for n in numeros) if all(numeros) else None


def x(*orden):
    correr("xdotool", *orden)


def raton(x_, y, *orden):
    ox, oy = ventana()[:2]
    x("mousemove", ox + x_, oy + y, "sleep", 0.08, *orden)


def clic(x_, y, pausa=0.8, boton=1):
    raton(x_, y, "click", boton)
    time.sleep(pausa)


def doble(x_, y, pausa=1.5):
    raton(x_, y, "click", "--repeat", 2, "--delay", 60, 1)
    time.sleep(pausa)


def rueda(x_, y, pasos):
    raton(x_, y, "click", "--repeat", abs(pasos), "--delay", 25, 4 if pasos > 0 else 5)


def tecla(*cuales, pausa=0.4):
    x("key", "--delay", 40, *cuales)
    time.sleep(pausa)


def escribir(texto, intro=True):
    x("type", "--delay", 15, texto)
    if intro:
        time.sleep(0.2)
        tecla("Return")


def foto(nombre, entera=False):
    CAPTURAS.mkdir(parents=True, exist_ok=True)
    caja = None if entera else ventana()
    imagen().crop(caja and (caja[0], caja[1], caja[0] + caja[2], caja[1] + caja[3])).save(CAPTURAS / f"{nombre}.png")


def abrir(*argumentos, exe=None, espera=True, **entorno):
    """Abre la app. Si se instala, sigue siendo el mismo proceso."""
    global APP
    APP = lanzar(exe or A.app, *argumentos, entorno=ENTORNO | entorno)
    if argumentos:
        esperar(lambda: MPRIS in bus("list"), 15, "la app")
    elif espera:
        esperar(ventana, 15, "la ventana")
        time.sleep(0.6)


def motores():
    """El reproductor y su auxiliar. Linux guarda solo las primeras 15 letras del nombre."""
    lista = []
    for proceso in Path("/proc").glob("[0-9]*"):
        try:
            if (proceso / "comm").read_text().strip() in ("soloist", "soloist_simulad"):
                lista.append(int(proceso.name))
        except OSError:
            pass
    return lista


def cerrar(exe=None):
    """Pide salir del todo, como desde el menú de la aplicación."""
    correr(exe or A.app, "--salir", entorno=ENTORNO)
    inicio = time.time()
    codigo = APP.wait(15)
    while motores() and time.time() - inicio < 5:
        time.sleep(0.05)
    demora = f"en {time.time() - inicio:.1f} s"
    comprobar(codigo == 0 and not motores(), f"sale limpio {demora} (código {codigo}, quedan {motores()})")


def control(ruta):
    with urllib.request.urlopen(f"{BASE}/control/{ruta}", timeout=10) as r:
        return json.load(r)


def comprobar(bien, que):
    print(("bien: " if bien else "FALLA: ") + que, flush=True)
    RESULTADOS["comprobaciones"].append([bool(bien), que])


# ---- La memoria --------------------------------------------------------------------------------


def memoria(pid):
    """Lo que cuenta la app, que son los datos; lo que muestra el Monitor del sistema de Plasma, que suma además las copias de lo
    que está en el disco; y lo que quedó comprimido. En MB."""
    try:
        texto = Path(f"/proc/{pid}/smaps_rollup").read_text()
    except OSError:
        return None
    valor = lambda clave: int(re.search(rf"^{clave}:\s+(\d+) kB", texto, re.M)[1]) / 1024
    return {"datos": valor("Pss") - valor("Pss_File"), "monitor": valor("Pss"), "apartada": valor("SwapPss")}


def medir(etiqueta, segundos=6, app=None, total=None):
    """Lo que ocupan la app y el motor, en muestras de un segundo. Se queda con la mayor."""
    muestras = []
    for _ in range(1 if A.rapido else segundos):
        partes = {"app": [memoria(APP.pid)], "motor": [memoria(p) for p in motores()]}
        muestras.append({(c, que): sum(m[que] for m in p if m) for c, p in partes.items() for que in ("datos", "monitor")})
        time.sleep(1)
    mayor = {c: round(max(m[c] for m in muestras), 2) for c in muestras[0]}
    r = {c: mayor[c, "datos"] for c in ("app", "motor")}
    RESULTADOS[etiqueta] = r
    print(
        f"{etiqueta}: app {r['app']} MB, motor {r['motor']} MB. "
        f"En el Monitor de Plasma: app {mayor['app', 'monitor']} MB, motor {mayor['motor', 'monitor']} MB",
        flush=True,
    )
    if app and not A.rapido:
        comprobar(r["app"] <= app and sum(r.values()) <= total, f"{etiqueta}: cumple la meta de {app} MB de {total}")
    return r


def asentar(segundos):
    time.sleep(1 if A.rapido else segundos)


def procesador():
    """Lo que ha trabajado la app, en milisegundos."""
    hilos = Path(f"/proc/{APP.pid}/task").glob("*/schedstat")
    return sum(int(h.read_text().split()[0]) for h in hilos) / 1e6


def esfuerzo():
    """Cuánto trabaja la app al usarla. `medir.py` hace lo mismo en Windows, para poder comparar."""
    r = RESULTADOS["procesador"]
    antes = procesador()
    rueda(700, 400, -60)
    rueda(700, 400, 60)
    time.sleep(0.5)
    r["ms por paso de la rueda"] = (procesador() - antes) / 120
    antes = procesador()
    for i in range(60):
        raton(700, cancion(i * 3 % 7)[1])
    time.sleep(0.5)
    r["ms por fila que cruza el puntero"] = (procesador() - antes) / 60
    raton(640, 20)
    print("procesador: " + ", ".join(f"{v:.2f} {c}" for c, v in r.items()), flush=True)


# ---- El recorrido ------------------------------------------------------------------------------


def preparar():
    # Los de un paso anterior harían creer que ya entró.
    control("olvidar-pedidos")
    foto("1-conectar")
    clic(560, 328)
    escribir("0123456789abcdef0123456789abcdef")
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


def con_cuenta():
    """Deja la app lista para usar. Así cada paso se puede correr solo."""
    if not (Path(ENTORNO["SONUS_DATOS"]) / "sesion.bin").exists():
        abrir()
        preparar()
        doble(*cancion(3))
        cerrar()


def usar():
    """Recorre lo que más memoria pide: listas largas, carátulas, búsquedas y fichas."""
    doble(*cancion(3))
    m = control("motor")
    comprobar(m["estado"] == "playing" and m["indice"] == 3, f"suena la canción elegida ({m['pista']})")
    clic(400, 616)
    m = control("motor")
    comprobar(64_000 < m["posicion"] < 69_000, f"un clic en la barra salta a ese punto ({m['posicion']} ms)")
    raton(*cancion(0))
    time.sleep(0.4)
    foto("5-sonando")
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
    foto("7-buscar")
    rueda(700, 500, -20)
    clic(*ALBUMES, 1.2)
    clic(*fila(2), 1.2)
    foto("8-album")
    clic(*ARTISTAS, 1.2)
    clic(*fila(1), 1.5)
    foto("9-artista")


def teclas():
    for nombre, apretar in (("la tecla multimedia", tecla_multimedia), ("la barra espaciadora", lambda: tecla("space"))):
        antes = control("motor")["estado"]
        apretar()
        time.sleep(0.8)
        en_medio = control("motor")["estado"]
        apretar()
        time.sleep(0.8)
        comprobar({antes, en_medio} == {"playing", "paused"}, f"{nombre} pausa y sigue ({antes}, {en_medio})")
        comprobar(control("motor")["estado"] == "playing", f"{nombre} la deja sonando")


def con_menu(nombre):
    """Abre el menú de una canción, lo retrata y lo cierra."""
    clic(*cancion(4), 1, boton=3)
    foto(nombre)
    tecla("Escape")


def en_otros_colores():
    """El escritorio cambia de colores y la app lo sigue sin reiniciarse."""
    colores = Path(ENTORNO["XDG_CONFIG_HOME"]) / "kdeglobals"
    for nombre, claro in (("11-claro", "239,240,241"), ("12-oscuro", "32,35,38")):
        colores.parent.mkdir(parents=True, exist_ok=True)
        colores.write_text(f"[Colors:Window]\nBackgroundNormal={claro}\n[General]\nColorScheme={nombre}\n")
        aviso = ("emit", "/KGlobalSettings", "org.kde.KGlobalSettings", "notifyChange", "ii", 0, 0)
        bus(*aviso)
        time.sleep(1)
        foto(nombre)
        r, g, b = imagen().getpixel(tuple(o + d for o, d in zip(ventana(), (6, 250))))[:3]
        comprobar((r + g + b > 380) == ("claro" in nombre), f"sigue los colores del escritorio ({nombre}: {r},{g},{b})")


def recorrido():
    abrir()
    preparar()
    usar()
    clic(*LISTAS)
    clic(*fila(1), 1.2)
    con_menu("10-menu")
    if not A.x11:
        en_otros_colores()
    raton(*SIGUIENTE)
    time.sleep(1.2)
    foto("13-nombre-de-boton")
    raton(*BARRA)
    time.sleep(0.6)
    foto("13-tiempo-en-la-barra")
    clic(244, 592)
    raton(640, 20)
    foto("13-ajustes")
    clic(100, 592)
    foto("13-consumo")
    clic(*fila(1), 1.2)
    teclas()
    raton(640, 20)
    medir("ventana, recién usada")
    antes, inicio = procesador(), time.time()
    asentar(45)
    RESULTADOS["procesador"] = {"ms por segundo, quieta": (procesador() - antes) / (time.time() - inicio)}
    medir("1. ventana abierta, con música", app=15, total=75)
    foto("15-quieta")
    esfuerzo()
    tecla("alt+F4")
    esperar(lambda: not ventana(), motivo="que se cierre la ventana")
    medir("bandeja, recién cerrada", 2)
    asentar(30)
    medir("2. en la bandeja, con música", 10, app=6, total=66)
    comprobar(control("motor")["estado"] == "playing", "la música sigue con la ventana cerrada")
    en_calma()
    if A.pausa:
        control("orden?command=pause")
        inicio = time.time()
        esperar(lambda: not control("motor")["conectado"], 620, "que se apague el motor")
        print(f"el motor se apagó a los {time.time() - inicio:.0f} s", flush=True)
        time.sleep(max(0, 605 - (time.time() - inicio)))
        medir("3. en pausa más de 10 minutos", 15, app=6, total=6)
    clic_en_la_bandeja()
    esperar(ventana, motivo="que vuelva la ventana")
    time.sleep(1.5)
    foto("17-de-vuelta")
    if A.pausa:
        clic(*REPRODUCIR, 4)
        m = control("motor")
        comprobar(m["estado"] == "playing" and m["posicion"] > 20_000, f"retoma donde iba ({m['posicion']} ms)")
    cerrar()


def en_calma():
    """En la bandeja, atender algo trae a la RAM partes del programa. Cuando ya no pasa nada más, la app las suelta.

    No se cuentan en lo que ella muestra, pero sí en el Monitor de Plasma.
    """
    for _ in range(2):
        tecla_multimedia()
        time.sleep(1.5)
    ocupada = ahora = memoria(APP.pid)["monitor"]
    inicio = time.time()
    while ahora > 2 and time.time() - inicio < 15:
        time.sleep(0.5)
        ahora = memoria(APP.pid)["monitor"]
    demora = f"a los {time.time() - inicio:.0f} s de usar el teclado"
    comprobar(ahora <= 2, f"en la bandeja, {demora} baja de {ocupada:.1f} a {ahora:.1f} MB")


def con_el_sistema():
    """Parte con la sesión, sin ventana. La tecla del teclado basta para que siga la música."""
    abrir("--bandeja")
    asentar(8)
    m = medir("recién iniciada en la bandeja")
    comprobar(not ventana() and m["motor"] == 0, "parte sin ventana y sin motor")
    comprobar(icono_de_la_bandeja(), "deja su icono en la bandeja")
    tecla_multimedia()
    esperar(lambda: control("motor")["estado"] == "playing", 15, "que siga la música")
    m = control("motor")
    comprobar(True, f"la tecla retoma la canción ({m['pista']}, {m['posicion']} ms)")
    cerrar()


def con_celular():
    """La cuenta suena en el celular: Sonus lo muestra, no se mete, y la trae cuando se lo piden."""
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    time.sleep(1)
    control("celular")
    time.sleep(1.5)
    foto("18-en-el-celular")
    bus("call", MPRIS, RUTA_MPRIS, "org.mpris.MediaPlayer2.Player", "Stop")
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


# Cuánto más abajo del clic queda cada opción del menú de una canción, si se abre hacia abajo.
DESCUBRIR, GUARDAR, A_PLAYLIST, QUITAR = 53, 126, 158, 190
# Y las del menú de una playlist.
NOMBRE, ELIMINAR = 94, 126


def elegir(donde, *opcion):
    """Clic derecho en ese lugar y después en una opción. Las de un submenú se eligen con el teclado."""
    cx, cy = donde
    clic(cx, cy, 0.5, boton=3)
    raton(cx + 60, cy + opcion[0])
    time.sleep(0.4)
    if len(opcion) == 1:
        return x("click", 1)
    foto("33-submenu")
    tecla(*["Down"] * opcion[1], "Return")


def columna():
    """Las playlists que muestra Sonus, según la copia que deja en el disco para la próxima vez."""
    return (Path(ENTORNO["SONUS_DATOS"]) / "cache/listas.json").read_text(encoding="utf-8")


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
    ajustes = Path(ENTORNO["SONUS_DATOS"]) / "ajustes.json"
    # Como quien entró antes de que Sonus pidiera permiso para cambiar playlists.
    ajustes.write_text(json.dumps(json.loads(ajustes.read_text(encoding="utf-8")) | {"cambia_listas": False}), encoding="utf-8")
    control("permisos?son=user-library-modify")
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    clic(*LISTAS)
    clic(*fila(2), 1.2)
    control("olvidar-pedidos")
    canciones, cuantas = control("listas")[1]["canciones"], len(control("listas"))
    nueva = lambda: control("listas")[0]
    elegir(cancion(1), A_PLAYLIST, 1)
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

    elegir(cancion(2), A_PLAYLIST, 2)
    esperar(lambda: nueva()["canciones"] == canciones[1:3], 5, "que se agregue")
    comprobar(True, "agrega otra a la playlist elegida")
    clic(*fila(1), 1.2)
    elegir(cancion(0), QUITAR)
    esperar(lambda: nueva()["canciones"] == [canciones[2]], 5, "que se quite")
    time.sleep(1)
    foto("36-sin-la-quitada")
    comprobar(True, "quita una de la playlist abierta")
    antes = canciones[2]["uri"] in control("gustan")
    elegir(cancion(0), GUARDAR)
    esperar(lambda: (canciones[2]["uri"] in control("gustan")) != antes, 5, "que se guarde")
    comprobar(True, f"la opción de guardar sabía si ya estaba guardada (antes: {antes})")

    # Con Spotify lento se nota si la ventana lo espera.
    control("demora?s=3")
    elegir(fila(1), NOMBRE)
    time.sleep(0.5)
    foto("37-cambiar-nombre")
    escribir("Asado del domingo")
    esperar(lambda: "Asado del domingo" in columna(), 2, "el nombre nuevo")
    comprobar(nueva()["nombre"] == "Domingo de asado", "el nombre nuevo se ve sin esperar a Spotify")
    foto("38-nombre-nuevo")
    esperar(lambda: nueva()["nombre"] == "Asado del domingo", 8, "que Spotify lo cambie")
    control("demora?s=0.03")
    elegir(fila(1), ELIMINAR)
    time.sleep(0.5)
    foto("39-eliminar")
    comprobar(len(control("listas")) == cuantas + 1, "antes de eliminar una playlist pregunta")
    tecla("Return")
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
    time.sleep(0.8)
    foto("41-sigue-una-parecida")
    clic(*LISTAS)
    clic(*fila(3), 1.2)
    canciones = control("listas")[2]["canciones"]
    elegir(cancion(1), DESCUBRIR)
    esperar(lambda: control("motor")["uri"] == canciones[1]["uri"], 5, "que suene la elegida")
    comprobar(not control("motor")["contexto"], "Descubrir parecidas la saca de su playlist")
    al_final()
    cerrar()


def sin_bandeja():
    """En un escritorio sin bandeja la música no se corta al cerrar la ventana, y en pausa la app no queda escondida."""
    con_bandeja(False)
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    clic(*REPRODUCIR, 0.1)
    esperar(lambda: control("motor")["estado"] == "playing", 10, "que suene")
    tecla("alt+F4")
    esperar(lambda: not ventana(), motivo="que se cierre la ventana")
    time.sleep(1)
    comprobar(APP.poll() is None and control("motor")["estado"] == "playing", "sin bandeja, con música sigue sonando")
    correr(A.app, entorno=ENTORNO)
    esperar(ventana, motivo="que vuelva la ventana")
    comprobar(APP.poll() is None, "abrirla otra vez trae la misma ventana")
    time.sleep(1)
    clic(*REPRODUCIR)
    esperar(lambda: control("motor")["estado"] == "paused", 5, "la pausa")
    tecla("alt+F4")
    comprobar(APP.wait(10) == 0 and not motores(), "sin bandeja y en pausa, cerrar la ventana la termina")
    con_bandeja(True)


def con_chip():
    """Si el equipo cifra con un chip lento, la ventana se abre igual de rápido y las canciones llegan después. Eso pasa una
    sola vez: hasta que se apague el equipo, la llave la recuerda el sistema."""
    global ENTORNO
    antes, aparte = ENTORNO, CREDENCIALES.with_suffix(".aparte")
    datos = CORRIDA / "chip"
    ENTORNO = antes | {"SONUS_DATOS": str(datos)}
    if CREDENCIALES.exists():
        sudo("mv", CREDENCIALES, aparte)
    lanzar("sudo", sys.executable, "-B", __file__, "--chip-de-mentira")
    esperar(CREDENCIALES.exists, motivo="el chip de mentira")

    def abrir_y_esperar(toma):
        control("olvidar-pedidos")
        inicio = time.time()
        abrir()
        se_ve = time.time() - inicio
        foto(toma)
        esperar(lambda: any("/me/tracks" in p for p in control("pedidos")), motivo="las canciones")
        return se_ve, time.time() - inicio

    try:
        abrir()
        preparar()
        cerrar()
        guardado = (datos / "sesion.bin").read_bytes()
        comprobar(guardado.startswith(b"sonus-systemd-1\n"), "el permiso queda cifrado con el chip")
        _, cargan = abrir_y_esperar("31-llave-recordada")
        comprobar(cargan < DEMORA_DEL_CHIP - 1, f"al abrirla otra vez no se espera al chip: las canciones cargan en {cargan:.1f} s")
        cerrar()
        comprobar(olvidar_la_llave(), "la llave estaba en el llavero de la cuenta")
        se_ve, cargan = abrir_y_esperar("32-chip-lento")
        bien = se_ve < DEMORA_DEL_CHIP - 1 < cargan < 2 * DEMORA_DEL_CHIP
        comprobar(bien, f"la ventana no espera al chip: se ve en {se_ve:.1f} s, y las canciones cargan en {cargan:.1f} s")
        cerrar()
    finally:
        with socket.socket(socket.AF_UNIX) as s:
            s.connect(str(CREDENCIALES))
            s.sendall(b"\0")
        sudo("rm", "-f", CREDENCIALES)
        if aparte.exists():
            sudo("mv", aparte, CREDENCIALES)
        ENTORNO = antes


def olvidar_la_llave():
    """Lo que pasa al apagar el equipo. Dice si la llave estaba."""
    keyctl, cuenta, quitar, buscar = 250, -4, 9, 10
    nucleo = ctypes.CDLL(None).syscall
    cual = nucleo(keyctl, buscar, cuenta, b"user", b"sonus", 0)
    return cual > 0 and nucleo(keyctl, quitar, cual, cuenta) == 0


def borrar():
    """Con la música sonando, borra todo y revisa que en el disco no quede nada de la persona."""
    abrir()
    esperar(lambda: control("motor")["conectado"], 30, "el motor")
    clic(244, 592)
    clic(927, 526)
    foto("21-confirmar")
    clic(927, 526, 3)
    foto("22-borrado")
    datos = Path(ENTORNO["SONUS_DATOS"])
    quedan = sorted(str(r.relative_to(datos)) for r in datos.rglob("*") if r.is_file())
    quedan = [q for q in quedan if q not in ("ajustes.json", "sonus.lock", "claro.colors", "oscuro.colors")]
    comprobar(not quedan, f"al desconectar se borra todo (quedan {quedan})")
    ajustes = json.loads((datos / "ajustes.json").read_text(encoding="utf-8"))
    comprobar(not ajustes["id_cliente"] and "retorno" not in ajustes, "los ajustes olvidan la cuenta y la canción")
    cerrar()


# ---- Instalarse --------------------------------------------------------------------------------


def lugares():
    casa = Path(ENTORNO["HOME"])
    iconos = casa / ".local/share/icons/hicolor"
    return {
        "programa": casa / ".local/bin" / ID,
        "menú": casa / f".local/share/applications/{ID}.desktop",
        "icono": iconos / f"scalable/apps/{ID}.svg",
        "icono chico": iconos / f"22x22/apps/{ID}.png",
    }


def exe():
    return Path(os.readlink(f"/proc/{APP.pid}/exe"))


def instalacion():
    """Abrir el archivo descargado la deja instalada, abrir uno más nuevo la actualiza, y se puede desinstalar."""
    descargas = Path(ENTORNO["HOME"]) / "Descargas"
    descargas.mkdir(parents=True, exist_ok=True)
    nueva, vieja = descargas / "Sonus", descargas / "Sonus-anterior"
    datos = A.app.read_bytes()
    version = re.search(rb"\nsonus-version:([0-9.]+)\n", datos)[1]
    # La anterior es la misma con otro número: basta para que la nueva la reemplace.
    vieja.write_bytes(datos.replace(b"\nsonus-version:" + version, b"\nsonus-version:" + b"0" + version[1:]))
    shutil.copy(A.app, nueva)
    for archivo in (nueva, vieja):
        archivo.chmod(0o755)
    abrir(exe=vieja, SONUS_INSTALAR="1")
    l = lugares()
    faltan = [n for n, r in l.items() if not r.exists()]
    comprobar(not faltan and exe() == l["programa"], f"queda instalada y sigue desde ahí (faltan {faltan}, corre {exe()})")
    # Un validador anterior a la norma 1.5 no conoce ni su número ni la clave que agregó. Los menús se los saltan.
    de_mas = ('"1.5" for key "Version"', '"SingleMainWindow"')
    avisos = [a for a in correr("desktop-file-validate", l["menú"]).splitlines() if not any(d in a for d in de_mas)]
    comprobar(not avisos, f"el menú de aplicaciones la acepta {avisos}")
    time.sleep(1)
    foto("28-instalada")

    anterior = APP
    abrir(exe=nueva, SONUS_INSTALAR="1")
    comprobar(anterior.wait(5) == 0, "la nueva cierra la anterior")
    esperar(lambda: exe() == l["programa"], motivo="que la nueva tome su lugar")
    comprobar(l["programa"].read_bytes() == datos, "y la reemplaza")
    esperar(ventana, motivo="la ventana de la nueva")
    time.sleep(1)
    foto("29-actualizada")
    mismo = APP.pid
    correr(nueva, entorno=ENTORNO | {"SONUS_INSTALAR": "1"}, plazo=15)
    comprobar(correr.codigo == 0 and APP.poll() is None and APP.pid == mismo, "abrir de nuevo la descargada no reinicia nada")
    desinstalar(l)


def desinstalar(l):
    correr(l["programa"], "--desinstalar", "--sin-preguntar", entorno=ENTORNO | {"SONUS_INSTALAR": "1"}, plazo=30)
    comprobar(correr.codigo == 0 and APP.wait(5) == 0 and not ventana(), "desinstalar cierra la app")
    quedan = [str(r) for r in l.values() if r.exists()]
    datos = Path(ENTORNO["SONUS_DATOS"]) if "SONUS_DATOS" in ENTORNO else Path(ENTORNO["HOME"]) / f".local/share/{ID}"
    for carpeta in (datos, Path(ENTORNO["HOME"]) / f".cache/{ID}"):
        quedan += [str(r) for r in carpeta.rglob("*") if r.is_file()]
    comprobar(not quedan, f"desinstalar no deja nada (quedan {quedan})")


# ---- De verdad ---------------------------------------------------------------------------------

CASA, CELULAR = "10.77.0.1", "10.77.0.2"


def sudo(*orden, plazo=300):
    return correr("sudo", *orden, plazo=plazo)


def desde_el_celular(*orden, plazo=20):
    return sudo("ip", "netns", "exec", "celular", *orden, plazo=plazo)


def otra_red():
    """Una red con otro equipo, que hace de celular: tiene su propia dirección y pasa por el cortafuegos."""
    sudo("ip", "netns", "add", "celular")
    sudo("ip", "link", "add", "casa0", "type", "veth", "peer", "name", "wlan0", "netns", "celular")
    sudo("ip", "addr", "add", f"{CASA}/24", "dev", "casa0")
    sudo("ip", "link", "set", "casa0", "up")
    for orden in (f"addr add {CELULAR}/24 dev wlan0", "link set wlan0 up", "link set lo up", "route add 224.0.0.0/4 dev wlan0"):
        desde_el_celular("ip", *orden.split())
    # El motor se anuncia por donde el sistema mande lo que es para toda la casa.
    sudo("ip", "route", "add", "224.0.0.0/4", "dev", "casa0")


def puerto_del_motor():
    """El que atiende en todas las direcciones, según el sistema y no según la app."""
    puertos = re.findall(r'(?:0\.0\.0\.0|\*|\[::\]):(\d+)\s.*"soloist"', sudo("ss", "-lntp"))
    return int(puertos[0]) if puertos else None


def saluda(desde=desde_el_celular, direccion=CASA):
    """Lo primero que hace el celular al encontrar un equipo: preguntarle quién es."""
    puerto = puerto_del_motor()
    r = desde("curl", "-sS", "-m", 4, f"http://{direccion}:{puerto}/zc?action=getInfo")
    nombre = re.search(r'"remoteName"\s*:\s*"([^"]*)"', r)
    return nombre[1] if nombre else None


PREGUNTA = """
import socket, struct, time
grupo, yo = "224.0.0.251", "%s"
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("", 5353))
s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton(grupo) + socket.inet_aton(yo))
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(yo))
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 0)
nombre = b"".join(bytes([len(p)]) + p for p in (b"_spotify-connect", b"_tcp", b"local")) + b"\\0"
s.sendto(struct.pack(">6H", 0, 0, 1, 0, 0, 0) + nombre + struct.pack(">2H", 12, 1), (grupo, 5353))
s.settimeout(1)
limite, quien = time.time() + 4, "nadie"
while quien == "nadie" and time.time() < limite:
    try:
        datos, origen = s.recvfrom(9000)
        if datos[2] & 0x80 and b"_spotify-connect" in datos:
            quien = f"contesta {origen[0]}"
    except TimeoutError:
        pass
print(quien)
""" % CELULAR


def lo_encuentra():
    """Cómo busca el celular los equipos de la casa."""
    return desde_el_celular("python3", "-c", PREGUNTA)


def pegar(orden, plazo=300):
    """Pega la orden en una terminal, como haría la persona, y dice que sí a lo que pregunte."""
    hijo, terminal = pty.fork()
    if hijo == 0:
        os.execvpe("bash", ("bash", "-c", orden), ESCRITORIO)
    salida, limite = b"", time.time() + plazo
    while time.time() < limite:
        if not select.select([terminal], [], [], 1)[0]:
            continue
        try:
            salida += os.read(terminal, 4096)
        except OSError:
            # Así avisa Linux que el programa terminó.
            break
        # zypper escribe cada opción de un color.
        sin_colores = re.sub(rb"\x1b\[[\d;]*\w", b"", salida)
        if re.search(rb"\[y/[^\]\n]*\][^\n]*$", sin_colores, re.I):
            os.write(terminal, b"y\n")
            salida += b"\n"
    os.close(terminal)
    os.waitpid(hijo, 0)
    return salida.decode(errors="replace").replace("\r", "")


def orden_del_asistente(desde=150, hasta=260):
    """Aprieta «Copiar la orden» y devuelve lo que quedó copiado. En Wayland el portapapeles es otro."""
    x11 = ("xclip", "-selection", "clipboard")
    copiar, pegar = (x11, (*x11, "-o")) if A.x11 else (("wl-copy",), ("wl-paste", "--no-newline"))
    subprocess.run(copiar, input=b"nada", env=ENTORNO, stdout=REGISTRO, stderr=REGISTRO)
    for y in range(desde, hasta, 14):
        clic(415, y, 0.3)
        copiado = correr(*pegar, entorno=ENTORNO)
        if copiado.startswith("sudo "):
            return copiado
    return None


def abrir_en_su_grupo(programa):
    """Como abren los programas Plasma y GNOME: cada uno en un grupo de procesos propio, dentro de la sesión."""
    global APP
    sesion = f"/run/user/{os.getuid()}"
    if not Path(sesion, "bus").exists():
        sudo("loginctl", "enable-linger", os.getuid())
        esperar(lambda: Path(sesion, "bus").exists(), 20, "la sesión de systemd")
    grupo = ("systemd-run", "--user", "--scope", "--quiet", "--collect")
    escritorio = [f"{c}={ENTORNO[c]}" for c in ("XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")]
    de_la_sesion = {"XDG_RUNTIME_DIR": sesion, "DBUS_SESSION_BUS_ADDRESS": f"unix:path={sesion}/bus"}
    APP = lanzar(*grupo, "env", *escritorio, programa, entorno=ENTORNO | de_la_sesion)
    esperar(ventana, 15, "la ventana")
    time.sleep(0.6)


def probar_paso(cortafuegos, consola):
    esperar(lambda: puerto_del_motor(), 20, "el puerto del motor")
    comprobar(saluda() is None, f"{cortafuegos} no deja entrar al celular (lo busca: {lo_encuentra()})")
    time.sleep(5)
    foto(f"26-{cortafuegos}")
    orden = orden_del_asistente()
    comprobar(orden and str(puerto_del_motor()) in orden, f"la app da la orden para {cortafuegos}: {orden}")
    if orden:
        print(correr(consola, "-c", orden, plazo=30), flush=True)
        quien = saluda()
        comprobar(quien == "Sonus", f"pegada en {consola}, el celular entra y encuentra a «{quien}» ({lo_encuentra()})")
    return orden


def cierres():
    """Lo que systemd tiene anotado para más tarde."""
    lista = correr("systemctl", "list-timers", "--all", "--no-legend", "--no-pager")
    return set(re.findall(r"(run-\S+)\.timer", lista))


def llego_la_hora(unidades):
    """Adelanta esos cierres, en vez de esperar la hora entera."""
    for unidad in unidades:
        print(sudo("systemctl", "start", f"{unidad}.service"), flush=True)
    time.sleep(1.5)


def con_ufw():
    """La orden le abre paso al celular por un rato, y no deja nada abierto pase lo que pase."""
    # Como lo deja el instalador de CachyOS.
    for orden in ("default deny incoming", "default allow outgoing", "--force enable"):
        sudo("ufw", *orden.split())
    ajenos = cierres()
    orden = probar_paso("ufw", "fish")
    if not orden:
        return
    puerto = str(puerto_del_motor())
    print(sudo("iptables", "-S", "ufw-user-input"), flush=True)
    primero = cierres() - ajenos
    comprobar(len(primero) == 1, f"queda anotado el cierre ({primero})")
    comprobar(puerto not in sudo("cat", "/etc/ufw/user.rules", "/etc/ufw/user6.rules"), "y la regla no queda guardada")

    correr("fish", "-c", orden, plazo=30)
    segundo = cierres() - ajenos - primero
    llego_la_hora(primero)
    comprobar(segundo and saluda() == "Sonus", f"pegarla otra vez la alarga ({segundo})")
    llego_la_hora(segundo)
    comprobar(puerto not in sudo("iptables", "-S") and saluda() is None, "después el paso se cierra solo")

    correr("fish", "-c", orden, plazo=30)
    abierto = saluda() == "Sonus"
    # Lo mismo que al apagar el equipo y encenderlo: ufw parte de lo que tiene guardado.
    sudo("ufw", "--force", "disable")
    sudo("ufw", "--force", "enable")
    comprobar(abierto and saluda() is None, "si el equipo se apaga antes, tampoco queda abierto")
    sudo("ufw", "--force", "disable")


def estrenar(como):
    """Abre la app que se publica tal como se descarga, y le da una clave para que baje el motor de Spotify."""
    global ENTORNO
    ENTORNO = {c: v for c, v in ENTORNO.items() if not c.startswith("SONUS_")}
    datos = Path(ENTORNO["HOME"]) / f".local/share/{ID}"
    datos.mkdir(parents=True, exist_ok=True)
    (datos / "ajustes.json").write_text('{"con_biblioteca":false}')
    descargada = Path(ENTORNO["HOME"]) / "Sonus"
    shutil.copy(A.publicada, descargada)
    como(descargada)
    comprobar(exe() == lugares()["programa"], f"la que se publica se instala ({exe()})")
    time.sleep(1)
    foto("23-instalar")
    clic(560, 258)
    escribir("clave-falsa-solo-para-probar")
    return datos


def con_motor():
    """El motor de Spotify en esta distribución. Si le falta algo, la app tiene que decir cómo se arregla."""
    global ENTORNO
    antes = ENTORNO
    datos = estrenar(lambda programa: abrir(exe=programa))
    registro = datos / "registro.txt"
    tropiezo = lambda: re.findall(r"instalación: (\w+): (.*)", registro.read_text() if registro.exists() else "")
    esperar(lambda: len(motores()) >= 2 or tropiezo(), 120, "el motor de verdad")
    if tropiezo() and tropiezo()[-1][0] == "falta":
        time.sleep(1)
        foto("30-falta-una-biblioteca")
        orden = orden_del_asistente(290, 560)
        comprobar(orden == tropiezo()[-1][1], f"falta una biblioteca y la app da la orden: {orden}")
        print(pegar(orden)[-600:], flush=True)
        clic(560, 258)
        tecla("Return")
        esperar(lambda: len(motores()) >= 2, 120, "el motor, después de instalar lo que faltaba")
    glibc = tuple(int(n) for n in os.confstr("CS_GNU_LIBC_VERSION").split()[1].split("."))
    if glibc < (2, 38):
        comprobar("glibc 2.38" in tropiezo()[-1][1], f"con glibc {glibc} la app dice por qué no se puede: {tropiezo()}")
        foto("31-sistema-viejo")
    else:
        time.sleep(5)
        foto("31-motor")
        quien = saluda(correr, "127.0.0.1")
        comprobar(quien == "Sonus", f"con glibc {glibc} el motor de Spotify anda y se presenta como «{quien}»")
    print("--- registro de la app\n" + (registro.read_text() if registro.exists() else "vacío"), flush=True)
    desinstalar(lugares())
    ENTORNO = antes


def por_generaciones():
    """CachyOS y Arch eligen por generaciones qué soltar de la RAM; Ubuntu no siempre."""
    cuales = Path("/sys/kernel/mm/lru_gen/enabled")
    if cuales.exists():
        venia = cuales.read_text().strip()
        sudo("sh", "-c", f"echo 7 > {cuales}")
        print(f"núcleo {os.uname().release}, generaciones: {cuales.read_text().strip()} (venía en {venia})", flush=True)


def crecer_y_volver(reposo):
    """El motor empieza a guardar más datos con la ventana abierta y sin que haya empezado una canción."""
    por_generaciones()
    grupo = Path("/sys/fs/cgroup" + Path(f"/proc/{APP.pid}/cgroup").read_text().strip().removeprefix("0::"))
    # Se escribe desde fuera en el final de un montón, que el motor tiene reservado y todavía no usa. Son ceros, que es lo que él
    # espera encontrar ahí si algún día lo ocupa. Quien escribe entra al grupo de la app, para que se le cuente a ella.
    llenar = (
        "import re, sys\n"
        "open(sys.argv[1] + '/cgroup.procs', 'w').write('0')\n"
        "for p in sys.argv[2:]:\n"
        "    for l in open(f'/proc/{p}/maps'):\n"
        "        zona = re.match(r'(\\w+)-(\\w+) ---p \\S+ \\S+ 0 *$', l)\n"
        "        if zona and int(zona[2], 16) - int(zona[1], 16) > 40 << 20:\n"
        "            m = open(f'/proc/{p}/mem', 'r+b', 0)\n"
        "            for d in range(1, (20 << 20) // 4096 + 1):\n"
        "                m.seek(int(zona[2], 16) - d * 4096); m.write(b'\\0' * 4096)\n"
        "            sys.exit()\n"
        "sys.exit('no tiene dónde')\n"
    )
    fallo = sudo("python3", "-c", llenar, grupo, *motores())
    crecido = medir("motor real, crecido", 2)["motor"]
    comprobar(crecido > reposo + 10, f"el motor creció de {reposo} a {crecido} MB {fallo}")
    motor = lambda: sum(memoria(p)["datos"] for p in motores())
    inicio = time.time()
    while motor() > reposo + 6 and time.time() - inicio < 150:
        time.sleep(1)
    quedo, demora = medir("motor real, tras crecer con la ventana abierta", 2)["motor"], time.time() - inicio
    comprobar(quedo <= reposo + 6, f"lo recupera sin cerrar la ventana: {quedo} MB a los {demora:.0f} s")
    # Su programa tiene que seguir a mano: si no, lo que se le pida después espera al disco.
    lecturas, dicho = volver_a_usar(grupo)
    print(f"tras recuperar, {dicho}; la segunda vez, {volver_a_usar(grupo)[1]}", flush=True)
    comprobar(lecturas <= 40 and saluda() == "Sonus", f"y lo próximo que hace no espera al disco ({lecturas} lecturas)")


def volver_a_usar(grupo):
    """Le pide algo al motor y a la app, y cuenta cuántas veces leyeron del disco y cuánto se detuvieron a esperarlo."""

    def cuenta():
        estado = dict(l.split() for l in (grupo / "memory.stat").read_text().splitlines())
        espera = re.search(r"^some .*total=(\d+)", (grupo / "io.pressure").read_text(), re.M)[1]
        # Lo que estaba comprimido en la RAM vuelve sin pasar por el disco.
        comprimidas = int(estado.get("pswpin", 0))
        return int(estado["pgmajfault"]) - comprimidas, int(espera) / 1000, comprimidas

    lecturas, espera, comprimidas = cuenta()
    pregunta = f"http://{CASA}:{puerto_del_motor()}/zc?action=getInfo"
    respuesta = correr("curl", "-s", "-o", "/dev/null", "-m", 4, "-w", "%{time_total}", pregunta)
    clic(244, 592)
    clic(100, 592)
    despues = cuenta()
    lecturas, espera, comprimidas = (d - a for d, a in zip(despues, (lecturas, espera, comprimidas)))
    return lecturas, (
        f"el motor contesta en {float(respuesta) * 1000:.1f} ms, y entre él y dos clics en la ventana leen del disco "
        f"{lecturas} veces y lo esperan {espera:.1f} ms, y descomprimen {comprimidas} páginas"
    )


def con_musica():
    """Cuánto ocupa el motor mientras suena y al cambiar de canción.

    El de Spotify no suena sin una cuenta. Uno de mentira usa la RAM como se vio que la usa él en un equipo con CachyOS.
    """
    global ENTORNO
    antes = ENTORNO
    motor, propio = CORRIDA / "con-musica" / A.motor.name, A.motor.read_bytes()
    motor.parent.mkdir()
    with motor.open("wb") as f:
        f.write(propio + os.urandom((35 << 20) - len(propio)))
        # Si no llega al disco antes de partir, el sistema lo escribe mientras se mide.
        os.fsync(f.fileno())
    motor.chmod(0o755)
    ENTORNO = antes | {"SONUS_MOTOR": str(motor), "SONUS_RAM_CON_MUSICA": "1"}
    por_generaciones()
    abrir_en_su_grupo(A.app)
    esperar(lambda: control("motor")["conectado"], 30, "el motor")

    def seguir(segundos):
        """Lo que ocupa en cada segundo."""
        inicio, cifras, monitor = time.time(), [], []
        for s in range(segundos):
            ahora = [memoria(p) for p in motores()]
            cifras.append(round(sum(m["datos"] for m in ahora)))
            monitor.append(round(sum(m["monitor"] for m in ahora)))
            time.sleep(max(0, inicio + s + 1 - time.time()))
        print("MB por segundo:", *cifras, "\n  en el Monitor de Plasma:", *monitor, flush=True)
        return cifras

    # Al empezar una canción se mira al motor y se le quita lo que no usa: lo primero a los 7 segundos y medio, y lo último a los
    # 25 y medio. Si cambia antes, se parte de nuevo.
    doble(*cancion(3))
    primera = seguir(13)
    clic(*SIGUIENTE, pausa=0)
    siguiente = seguir(34)
    RESULTADOS["motor con música, por segundo"] = [primera, siguiente]
    for cual, cifras in (("primera", primera), ("siguiente", siguiente)):
        al_partir, despues = max(cifras[:6]), max(cifras[9:])
        que = f"con la {cual}, el motor sube a {al_partir} MB, y desde los 9 segundos no pasa de {despues}"
        # Antes de la primera nunca se le ha quitado nada.
        comprobar(al_partir > (20 if cifras is primera else 0) and despues <= 14, que)
    comprobar(max(siguiente[28:]) <= 10, f"y cuando ya cargó, de {max(siguiente[28:])}")
    demoras = re.findall(r"en (\d+) µs", next(Path(ENTORNO["SONUS_DATOS"]).rglob("motor.log")).read_text())
    comprobar(int(demoras[-1]) < 20_000, f"sin que la canción espere al disco ({', '.join(demoras)} µs)")
    cerrar(A.app)
    ENTORNO = antes


def de_verdad():
    """Sin nada de mentira: se instala, descarga el motor de Spotify, lo enciende y le abre paso al celular.

    Usa la app que se publica. Sin cuenta no puede sonar.
    """
    global ENTORNO
    antes = ENTORNO
    otra_red()
    datos = estrenar(abrir_en_su_grupo)
    time.sleep(1)
    foto("24-descargando")
    inicio = time.time()
    esperar(lambda: len(motores()) >= 2, 120, "el motor de verdad")
    print(f"motor instalado y encendido en {time.time() - inicio:.0f} s", flush=True)
    time.sleep(8)
    foto("25-esperando")
    medir("motor real encendido, sin cuenta")
    comprobar(saluda() == "Sonus", f"sin cortafuegos el celular entra ({lo_encuentra()})")
    comprobar(orden_del_asistente() is None, "y la app no le pide nada a la persona")

    con_ufw()
    sudo("systemctl", "start", "firewalld")
    print(f"firewalld: {sudo('firewall-cmd', '--state')}, zona {sudo('firewall-cmd', '--get-default-zone')}", flush=True)
    probar_paso("firewalld", "bash")
    print(sudo("firewall-cmd", "--list-ports"), flush=True)
    sudo("firewall-cmd", "--timeout=2s", "--add-port=4321/tcp")
    abierto = "4321" in sudo("firewall-cmd", "--list-ports")
    time.sleep(4)
    comprobar(abierto and "4321" not in sudo("firewall-cmd", "--list-ports"), "firewalld cierra solo lo que se abre por un rato")
    sudo("systemctl", "stop", "firewalld")

    cerrar(lugares()["programa"])
    abrir_en_su_grupo(lugares()["programa"])
    print(Path(f"/proc/{APP.pid}/cgroup").read_text().strip(), flush=True)
    esperar(lambda: len(motores()) >= 2, 30, "el motor otra vez")
    medir("motor real, recién encendido")
    # A los 3 segundos de abrir la ventana se empieza a mirar qué está usando, y a los 10 y medio se aparta lo demás.
    time.sleep(12)
    queda = medir("motor real, después de devolver lo que no usa")["motor"]
    comprobar(queda < 4 and saluda() == "Sonus", f"el motor devuelve la memoria que no usa ({queda} MB) y sigue atendiendo")
    apartada = sum(memoria(p)["apartada"] for p in motores())
    comprobar(apartada > 2, f"sus datos quedan comprimidos en la RAM ({apartada:.1f} MB)")

    crecer_y_volver(queda)

    registro = datos / "soloist/motor.log"
    print("--- registro del motor\n" + registro.read_text(errors="replace")[:3000], flush=True)
    registro = datos / "registro.txt"
    print("--- registro de la app\n" + (registro.read_text() if registro.exists() else "vacío"), flush=True)
    desinstalar(lugares())
    ENTORNO = antes


PASOS = {
    "recorrido": recorrido,
    "inicio": con_el_sistema,
    "celular": con_celular,
    "cortes": con_cortes,
    "menu": en_menu,
    "sin_bandeja": sin_bandeja,
    "chip": con_chip,
    "instalacion": instalacion,
    "borrar": borrar,
    "motor": con_motor,
    "musica": con_musica,
    "real": de_verdad,
}


def main():
    global A, BASE, ENTORNO, ESCRITORIO, CAPTURAS, RESULTADOS, REGISTRO, CORRIDA, PANEL
    if "--bandeja-de-mentira" in sys.argv:
        return bandeja_de_mentira()
    if "--chip-de-mentira" in sys.argv:
        return chip_de_mentira()
    p = argparse.ArgumentParser()
    p.add_argument("--app", type=Path, required=True)
    p.add_argument("--motor", type=Path, required=True)
    p.add_argument("--publicada", type=Path, help="la app sin simulación, para los pasos motor y real")
    p.add_argument("--salida", type=Path, default=Path("medicion-linux"))
    p.add_argument("--puerto", type=int, default=8920)
    p.add_argument("--x11", action="store_true")
    p.add_argument("--pausa", action="store_true")
    p.add_argument("--rapido", action="store_true", help="no espera a que la memoria se asiente")
    p.add_argument("--pasos", default="recorrido,inicio,celular,cortes,menu,sin_bandeja,instalacion,borrar")
    A = p.parse_args()
    A.app, A.motor = A.app.resolve(), A.motor.resolve()
    BASE, PANEL = f"http://127.0.0.1:{A.puerto}", None
    salida = A.salida.resolve()
    CAPTURAS, RESULTADOS = salida / "capturas", {"comprobaciones": []}
    casa = salida / "casa"
    casa.mkdir(parents=True, exist_ok=True)
    # La ruta de un enchufe no puede ser larga.
    CORRIDA = Path(tempfile.mkdtemp(prefix="sonus-"))
    ajenas = ("WAYLAND_", "XDG_", "DBUS_", "SONUS_", "DISPLAY")
    limpio = {c: v for c, v in os.environ.items() if not c.startswith(ajenas)}
    limpio |= {"XDG_RUNTIME_DIR": str(CORRIDA), "DBUS_SESSION_BUS_ADDRESS": f"unix:path={CORRIDA}/bus"}
    ESCRITORIO = limpio | {"DISPLAY": DISPLAY}
    propias = {
        "HOME": str(casa),
        "XDG_CURRENT_DESKTOP": "KDE",
        "XDG_CONFIG_HOME": str(casa / ".config"),
        "SONUS_SIMULACION": BASE,
        "SONUS_MOTOR": str(A.motor),
        "SONUS_DATOS": str(CORRIDA / "datos"),
    }
    donde = {"DISPLAY": DISPLAY} if A.x11 else {"WAYLAND_DISPLAY": "wayland-1"}
    ENTORNO = limpio | propias | donde
    REGISTRO = open(salida / "registro.txt", "w")
    orden = (sys.executable, "-B", "spotify.py", "--puerto", A.puerto, "--sin-emparejar")
    try:
        levantar_escritorio()
        con_bandeja(True)
        lanzar(*orden, cwd=AQUI / "simulador")
        time.sleep(1)
        for paso in A.pasos.split(","):
            print(f"--- {paso}", flush=True)
            inicio = time.time()
            if paso not in ("recorrido", "chip", "motor", "real"):
                con_cuenta()
            PASOS[paso]()
            print(f"({paso}: {time.time() - inicio:.0f} s)", flush=True)
    finally:
        for p in reversed(HIJOS):
            p.terminate()
        registro = CORRIDA / "datos/registro.txt"
        if registro.exists():
            print("--- registro de la app\n" + registro.read_text(encoding="utf-8"), flush=True)
        (salida / "resultados.json").write_text(json.dumps(RESULTADOS, ensure_ascii=False, indent=1), encoding="utf-8")
    if any(not bien for bien, _ in RESULTADOS["comprobaciones"]):
        raise SystemExit("Hay comprobaciones que fallaron")


if __name__ == "__main__":
    main()
