"""Spotify de mentira: la Web API, el inicio de sesión, las imágenes y el cerebro del motor.

Sirve para probar Sonus completo sin cuenta, sin internet y sin Soloist. La app se compila con
`--features simulacion` y se le dice dónde está este servidor:

    python spotify.py --puerto 8900
    SONUS_SIMULACION=http://127.0.0.1:8900  SONUS_MOTOR=…/soloist_simulado.exe  Sonus.exe

El motor simulado se conecta al puerto siguiente (8901) y solo pasa mensajes de un lado a otro: las
decisiones se toman aquí. Con `GET /control/…` una prueba puede mirar y cambiar lo que ocurre.
"""

import argparse
import json
import random
import re
import socketserver
import ssl
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, unquote, urlsplit
from urllib.request import urlopen

from catalogo import ME_GUSTA, Catalogo, caratula, id_de, imagenes, uri

DISPOSITIVO, CELULAR = "f3a1" * 10, "ce11" * 10
C = Catalogo()
CANDADO = threading.RLock()


def ahora():
    return int(time.time() * 1000)


# ---- Formas de la Web API ----------------------------------------------------------------------


def j_artista(id_, completo=False):
    a = C.artistas[id_]
    salida = {
        "external_urls": {"spotify": f"https://open.spotify.com/artist/{id_}"},
        "href": f"https://api.spotify.com/v1/artists/{id_}",
        "id": id_,
        "name": a["name"],
        "type": "artist",
        "uri": a["uri"],
    }
    return salida | {"genres": [], "images": imagenes("art" + id_)} if completo else salida


def j_album(id_):
    a = C.albumes[id_]
    return {
        "album_type": "album" if len(a["pistas"]) > 1 else "single",
        "total_tracks": len(a["pistas"]),
        "external_urls": {"spotify": f"https://open.spotify.com/album/{id_}"},
        "href": f"https://api.spotify.com/v1/albums/{id_}",
        "id": id_,
        "images": imagenes(id_),
        "name": a["name"],
        "release_date": f"{a['anio']}-03-14",
        "release_date_precision": "day",
        "type": "album",
        "uri": a["uri"],
        "artists": [j_artista(a["artista"])],
    }


def j_pista(id_, con_album=True):
    p = C.pistas[id_]
    salida = {
        "artists": [j_artista(a) for a in p["artistas"]],
        "disc_number": 1,
        "duration_ms": p["ms"],
        "explicit": p["explicita"],
        "external_urls": {"spotify": f"https://open.spotify.com/track/{id_}"},
        "href": f"https://api.spotify.com/v1/tracks/{id_}",
        "id": id_,
        "is_local": False,
        "is_playable": p["disponible"],
        "name": p["name"],
        "preview_url": None,
        "track_number": p["numero"],
        "type": "track",
        "uri": p["uri"],
    }
    return salida | {"album": j_album(p["album"])} if con_album else salida


def j_lista(id_):
    p = C.listas[id_]
    de_spotify = {"owner": {"display_name": "Spotify", "id": "spotify", "type": "user"}, "items": None} if p["n"] < 0 else {}
    de_radio = p["n"] % 5 == 0
    return {
        "collaborative": p["n"] == 13,
        "description": "",
        "external_urls": {"spotify": f"https://open.spotify.com/playlist/{id_}"},
        "href": f"https://api.spotify.com/v1/playlists/{id_}",
        "id": id_,
        "images": [{"url": f"https://i.scdn.co/image/lis{id_}-300", "height": None, "width": None}] if p["pistas"] else [],
        "name": p["name"],
        "owner": {
            "display_name": "Radio Volantín" if de_radio else "Bruno",
            "id": "volantin" if de_radio else "bruno",
            "type": "user",
        },
        "public": False,
        "snapshot_id": "AAAA",
        "items": {"href": "", "total": len(p["pistas"])},
        "type": "playlist",
        "uri": p["uri"],
    } | de_spotify


def pagina(ids, dar, q, tope):
    desde = int(q.get("offset", 0))
    limite = min(int(q.get("limit", 20)), tope)
    return {
        "href": "",
        "limit": limite,
        "next": "…" if desde + limite < len(ids) else None,
        "offset": desde,
        "previous": None,
        "total": len(ids),
        "items": [i and dar(i) for i in ids[desde : desde + limite]],
    }


def con_escondidas(ids):
    """Spotify manda vacías las listas que no muestra a otras apps, y las cuenta igual."""
    return [i for n, id_ in enumerate(ids) for i in ([None, id_] if n % 2 else [id_])]


def llano(texto):
    return texto.lower().translate(str.maketrans("áéíóúñü", "aeiounu"))


def buscar(q):
    texto = llano(q.get("q", ""))
    # Con artist:"…" se busca solo en el nombre del artista.
    de_quien = re.fullmatch(r'artist:"(.*)"', texto)
    palabras = (de_quien[1] if de_quien else texto).split()

    def calza(*campos):
        junto = llano(" ".join(campos))
        return all(p in junto for p in palabras)

    artista = lambda id_: C.artistas[id_]["name"]
    pistas = [i for i, p in C.pistas.items() if calza("" if de_quien else p["name"], artista(p["artistas"][0]))]
    pistas.sort(key=lambda i: not llano(C.pistas[i]["name"]).startswith(texto))
    todo = {
        "track": ("tracks", pistas, j_pista),
        "artist": ("artists", [i for i, a in C.artistas.items() if calza(a["name"])], lambda i: j_artista(i, True)),
        "album": ("albums", [i for i, a in C.albumes.items() if calza(a["name"], artista(a["artista"]))], j_album),
        "playlist": ("playlists", con_escondidas(i for i, p in C.listas.items() if calza(p["name"])), j_lista),
    }
    tipos = q.get("type", "track").split(",")
    return {todo[t][0]: pagina(todo[t][1], todo[t][2], q, 10) for t in tipos if t in todo}


def pistas_de(contexto):
    """Direcciones de las canciones de una lista, un álbum o un artista."""
    if contexto == ME_GUSTA:
        return [C.pistas[i]["uri"] for i in C.gustan]
    clase, id_ = contexto.split(":")[1:]
    if clase == "album":
        ids = C.albumes[id_]["pistas"]
    elif clase == "playlist":
        ids = C.listas[id_]["pistas"]
    elif clase == "artist":
        ids = [p for a in C.albumes.values() if a["artista"] == id_ for p in a["pistas"]][:10]
    else:
        ids = [id_]
    return [uri("track", i) for i in ids]


# ---- El motor ----------------------------------------------------------------------------------


def referencia(direccion, nombre):
    return {"uri": direccion, "entity_type": direccion.split(":")[1], "decorations": {"identity": {"name": nombre}}}


class Motor:
    """Lo que Soloist haría con el audio, sin audio.

    La música es de la cuenta, no del motor. Si suena en el celular, el motor cuenta lo que pasa allá, y
    una orden cualquiera le llegaría al celular.
    """

    def __init__(self):
        self.emparejado = self.con_internet = True
        self.demora = 0.25
        # Si al terminar una playlist Spotify sigue con otras canciones.
        self.autoplay = False
        self.conexion = None
        self.nombre = ""
        self.celular = self.dentro = False
        self.olvidar()
        threading.Thread(target=self.vigilar, daemon=True).start()

    def olvidar(self):
        """Lo que se pierde si se cierra el motor."""
        if not self.celular:
            self.lista, self.indice, self.contexto, self.cola = [], 0, "", []
            self.sonando, self.posicion, self.desde = False, 0, ahora()
            self.aleatorio, self.repetir = False, "off"
            self.sola = False
            self.propias = 0
        self.volumen, self.activo, self.molestias = 40, False, []
        self.avance = 0

    # -- Conexión --

    def conectar(self, conexion, saludo):
        with CANDADO:
            self.olvidar()
            self.conexion, self.nombre = conexion, saludo["nombre"]
            self.volumen = saludo["volumen"]
            self.sesion(False)
            if not self.emparejado:
                return self.anotar(f"waiting for login — connect to '{self.nombre}' from your Spotify app")
            self.anotar("restoring session")
        time.sleep(self.demora)
        with CANDADO:
            self.entrar()

    def entrar(self):
        if self.con_internet:
            self.anotar("logged in as bruno")
            self.sesion(True)
            self.foto()
        else:
            self.anotar("login failed: make sure the API key is valid")

    def sesion(self, dentro):
        self.dentro = dentro
        self.decir(type="auth_state", logged_in=dentro, is_active=self.activo, device_name=self.nombre)

    def cortar(self):
        """Se cae internet. El motor intenta entrar de nuevo, no puede y se queda afuera hasta reiniciarlo."""
        self.con_internet = self.activo = self.sonando = False
        self.anotar("logged out")
        self.sesion(False)
        self.entrar()

    def anotar(self, texto):
        """Una línea para el registro del motor, que no pasa por el WebSocket."""
        self.decir(type="registro", texto=time.strftime("%Y-%m-%d %H:%M:%S.000: ") + texto)

    def decir(self, **mensaje):
        if self.conexion:
            try:
                self.conexion.wfile.write((json.dumps(mensaje, ensure_ascii=False) + "\n").encode())
            except OSError:
                self.conexion = None

    # -- Estado --

    def actual(self):
        return self.lista[self.indice] if self.lista else ""

    def ms(self):
        p = C.pistas.get(self.actual().split(":")[-1])
        return p["ms"] if p else 0

    def donde(self):
        return min(self.posicion + (ahora() - self.desde if self.sonando else 0), self.ms())

    def entidad(self, direccion=None):
        direccion = direccion or self.actual()
        if not direccion:
            return {"uri": "", "entity_type": "", "decorations": {}}
        p = C.pistas[direccion.split(":")[-1]]
        album = C.albumes[p["album"]]
        fotos = [("small", 64), ("default", 300), ("large", 640)]
        return {
            "uri": direccion,
            "entity_type": "track",
            "decorations": {
                "identity": {"name": p["name"]},
                "visual_identity": {
                    "cover": [{"url": f"https://i.scdn.co/image/{album['id']}-{n}", "size": s} for s, n in fotos]
                },
                "parent": {"entity": referencia(album["uri"], album["name"])},
                "creators": [{"entity": referencia(C.artistas[a]["uri"], C.artistas[a]["name"])} for a in p["artistas"]],
                "playback": {"duration_ms": p["ms"], "content_ratings": ["explicit"] if p["explicita"] else []},
            },
        }

    def ancla(self):
        return {"position_ms": self.donde(), "timestamp_ms": ahora(), "speed": 1.0 if self.sonando else 0.0}

    def j_contexto(self):
        if not self.contexto:
            return {"uri": "", "entity_type": "", "decorations": {}}
        id_ = self.contexto.split(":")[-1]
        for grupo in (C.listas, C.albumes, C.artistas):
            if id_ in grupo:
                return referencia(self.contexto, grupo[id_]["name"])
        return referencia(self.contexto, "Canciones que te gustan")

    def estado(self):
        return "playing" if self.sonando else "paused" if self.lista else "idle"

    def foto(self):
        self.decir(
            type="playback_state",
            status=self.estado(),
            item=self.entidad(),
            context=self.j_contexto(),
            position=self.ancla(),
            volume=self.volumen,
            is_active=self.activo,
            options=self.opciones(),
            audio_quality={"tier": "lossless", "source_bit_depth": 16},
            available_actions={"pause": {}, "seek": {}},
        )

    def opciones(self):
        return {"shuffle": self.aleatorio, "repeat": self.repetir, "playback_speed": 1.0, "modes": {}}

    def sonar(self, si, posicion=None):
        self.posicion = self.donde() if posicion is None else posicion
        self.sonando, self.desde = si, ahora()

    # -- Celular --

    def al_celular(self):
        """Pone a sonar el celular, con lo que había aquí o con las canciones que te gustan."""
        self.celular = True
        self.ubicar(False)
        if not self.lista:
            self.contexto, self.lista = ME_GUSTA, pistas_de(ME_GUSTA)
        self.decir(type="track_changed", item=self.entidad())
        self.sonar(True)
        self.avisar_marcha()

    def ubicar(self, aqui):
        if self.activo != aqui:
            self.activo = aqui
            self.anotar("became active device" if aqui else "no longer active device")
            self.decir(type="device_changed", is_active=aqui, device_name=self.nombre)

    def traer(self):
        """La cuenta pasa a este equipo, en el orden en que Soloist lo cuenta: quién suena lo dice al final."""
        with CANDADO:
            if self.activo or not self.sonando:
                self.celular = False
                return self.ubicar(True)
            self.celular = False
            self.sonar(False)
            self.decir(type="playback_changed", status="idle")
        time.sleep(self.demora)
        for _ in range(2):
            self.decir(type="playback_changed", status="buffering")
        time.sleep(self.demora * 2)
        with CANDADO:
            self.sonar(True)
            self.avisar_marcha()
        time.sleep(0.14)
        with CANDADO:
            self.ubicar(True)

    # -- Órdenes --

    def abrir(self, contexto, lista, indice, posicion, sola=False):
        with CANDADO:
            self.celular, self.contexto, self.sola = False, contexto, sola
            self.lista, self.indice, self.propias = lista, indice, len(lista)
            self.ubicar(True)
            self.decir(type="context_changed", context=self.j_contexto())
            self.empezar(posicion)

    def empezar(self, posicion=0):
        self.sonar(False, posicion)
        self.decir(type="track_changed", item=self.entidad())
        self.contar_cola(con_nombre=False)
        self.decir(type="playback_changed", status="buffering")
        threading.Timer(self.demora, self.arrancar, (self.actual(),)).start()

    def arrancar(self, esperada):
        with CANDADO:
            if self.actual() == esperada and not self.sonando:
                self.sonar(True)
                self.avisar_marcha()

    def anotar_avance(self):
        """La línea que Soloist escribe al empezar, al pausar y cada diez segundos mientras suena."""
        self.avance = ahora()
        p = C.pistas[self.actual().split(":")[-1]]
        reloj = lambda ms: f"{ms // 60_000}:{ms // 1000 % 60:02}"
        autores = ", ".join(C.artistas[a]["name"] for a in p["artistas"])
        que = "playing" if self.sonando else "paused"
        self.anotar(f'{que} {p["uri"]} "{p["name"]}" by "{autores}" [{reloj(self.donde())} / {reloj(p["ms"])}]')

    def avisar_marcha(self):
        if self.activo and self.lista:
            self.anotar_avance()
        self.decir(type="playback_changed", status=self.estado())
        self.decir(type="position_sync", position=self.ancla())
        self.foto()

    def contar_cola(self, hasta=10, con_nombre=True):
        """Lo que viene. Cuando recién lo elige, el motor todavía no sabe cómo se llama cada una."""

        def una(direccion, origen):
            item = self.entidad(direccion) if con_nombre else {"uri": direccion, "entity_type": "track", "decorations": {}}
            return {"uid": direccion[-8:], "source": origen, "item": item}

        siguen = [una(u, "queue") for u in self.cola]
        for i, u in list(enumerate(self.lista))[self.indice + 1 :]:
            siguen.append(una(u, "autoplay" if i >= self.propias else "context"))
        self.decir(type="queue_changed", previous=[], upcoming=siguen[:hasta])

    def saltar(self, paso, solo=False):
        if self.cola and paso > 0:
            self.lista.insert(self.indice + 1, self.cola.pop(0))
            self.propias += 1
        if solo and self.repetir == "track":
            paso = 0
        elif self.aleatorio and paso > 0 and not self.cola:
            paso = random.randrange(1, max(2, len(self.lista)))
        siguiente = self.indice + paso
        de_lista = ":playlist:" in self.contexto and self.autoplay
        if (self.sola or de_lista) and siguiente >= len(self.lista) and self.repetir == "off":
            if not solo and self.sola:
                # Mientras no termina, Spotify todavía no elige lo que sigue y no hay a dónde ir.
                return
            self.lista += self.parecidas()
            self.contexto, self.sola = "", True
        if siguiente >= len(self.lista) and self.repetir == "off" and not self.aleatorio:
            self.sonar(False, 0)
            self.indice = 0
            self.avisar_marcha()
            return
        self.indice = siguiente % max(1, len(self.lista))
        self.empezar()

    def parecidas(self):
        """Lo que Spotify llama Autoplay: cuando termina lo que se pidió, sigue con otras de su artista."""
        ultima = C.pistas[self.actual().split(":")[-1]]
        suyas = [p["uri"] for p in C.pistas.values() if p["artistas"][0] == ultima["artistas"][0] and p["disponible"]]
        return [u for u in suyas if u not in self.lista][:11]

    def vigilar(self):
        while True:
            time.sleep(0.2)
            with CANDADO:
                if self.sonando and self.donde() >= self.ms():
                    self.saltar(1, solo=True)
                elif self.sonando and self.activo and ahora() - self.avance >= 10_000:
                    self.anotar_avance()

    def orden(self, m):
        with CANDADO:
            self._orden(m)

    def _orden(self, m):
        nombre = m.get("command")
        if not self.dentro:
            return self.decir(type="error", message="command requires authentication")
        if nombre == "get_state":
            return self.foto()
        if nombre == "get_queue":
            return self.contar_cola(m.get("limit", 10))
        if nombre == "activate":
            self.decir(type="command_result", command=nombre)
            return threading.Thread(target=self.traer, daemon=True).start()
        if self.celular:
            self.molestias.append(nombre)
        if nombre == "play" and "uri" in m:
            pistas = pistas_de(m["uri"])
            es_lista = m["uri"].split(":")[1] != "track"
            return self.abrir(m["uri"] if es_lista else "", pistas, 0, 0, sola=not es_lista)
        if nombre == "add_to_queue":
            self.cola.append(m["uri"])
            return self.contar_cola()
        if nombre == "set_volume":
            # Soloist solo distingue 16 pasos.
            self.volumen = round(round(m["volume"] * 16 / 100) * 100 / 16)
            return self.decir(type="volume_changed", volume=self.volumen)
        if nombre in ("set_shuffle", "set_repeat_track", "set_repeat_context"):
            if nombre == "set_shuffle":
                self.aleatorio = m["enabled"]
            else:
                modo = nombre.rsplit("_", 1)[1]
                if m["enabled"]:
                    self.repetir = modo
                elif self.repetir == modo:
                    self.repetir = "off"
            return self.decir(type="options_changed", options=self.opciones())
        if not self.lista:
            return self.decir(type="error", message="nothing to play")
        if nombre == "play" or nombre == "pause":
            self.sonar(nombre == "play")
            self.avisar_marcha()
        elif nombre == "seek":
            self.sonar(self.sonando, max(0, min(m["position_ms"], self.ms())))
            self.decir(type="position_sync", position=self.ancla())
        elif nombre == "skip_next":
            self.saltar(1)
        elif nombre == "skip_prev":
            self.saltar(0 if self.donde() > 3000 else -1)
        self.decir(type="command_result", command=nombre)


M = Motor()


class Puente(socketserver.StreamRequestHandler):
    """Cada línea es un mensaje. La primera la manda el motor para presentarse."""

    def handle(self):
        try:
            threading.Thread(target=M.conectar, args=(self, json.loads(self.rfile.readline())), daemon=True).start()
            for linea in self.rfile:
                M.orden(json.loads(linea))
        except (OSError, ValueError):
            pass
        with CANDADO:
            if M.conexion is self:
                M.conexion = None
                M.olvidar()


# ---- Servidor ----------------------------------------------------------------------------------


class Falla(Exception):
    pass


class Pruebas:
    """Lo que las pruebas pueden mirar y cambiar."""

    pedidos = []
    falla = None  # (estado, veces, reintentar)
    demora = 0.03
    # Lo que la persona aceptó al entrar. Con «viejos» se hace como si hubiera entrado antes de que se pidieran más.
    permisos = ""


def puede_cambiar(id_):
    p = C.listas[id_]
    return p["n"] == 13 or p["n"] > 0 and p["n"] % 5 != 0


def api(metodo, ruta, q, cuerpo):
    """Devuelve (estado, objeto) para una dirección de la Web API."""
    partes = ruta.strip("/").split("/")[1:]
    match (metodo, *partes):
        case ("GET", "me"):
            return 200, {"display_name": "Bruno", "id": "bruno", "product": "premium", "type": "user"}
        case ("GET", "me", "playlists"):
            # También puede entregar menos de las que se le piden.
            return 200, pagina(con_escondidas(C.listas), j_lista, q, 20)
        case ("GET", "me", "albums"):
            dar = lambda i: {
                "added_at": "2026-01-01T00:00:00Z",
                "album": j_album(i)
                | {"tracks": {"total": 0, "items": [j_pista(p, False) for p in C.albumes[i]["pistas"]]}},
            }
            return 200, pagina(C.guardados, dar, q, 50)
        case ("GET", "me", "following"):
            return 200, {
                "artists": {
                    "items": [j_artista(i, True) for i in C.seguidos],
                    "total": len(C.seguidos),
                    "cursors": {"after": None},
                }
            }
        case ("GET", "me", "tracks"):
            return 200, pagina(C.gustan, lambda i: {"added_at": "2026-01-01T00:00:00Z", "track": j_pista(i)}, q, 50)
        case ("GET", "me", "library", "contains"):
            return 200, [u.split(":")[-1] in C.gustan for u in q["uris"].split(",")]
        case ("DELETE", "me", "library") if ":playlist:" in q["uris"]:
            if "playlist-modify-public" not in Pruebas.permisos:
                return 403, {"error": {"status": 403, "message": "Insufficient client scope"}}
            del C.listas[q["uris"].split(":")[-1]]
            return 200, None
        case ("PUT" | "DELETE", "me", "library"):
            for u in q["uris"].split(","):
                id_ = u.split(":")[-1]
                if id_ in C.gustan:
                    C.gustan.remove(id_)
                if metodo == "PUT":
                    C.gustan.insert(0, id_)
            return 200, None
        case ("GET", "me", "player", "queue"):
            siguen = M.cola + M.lista[M.indice + 1 : M.indice + 21]
            return 200, {"currently_playing": None, "queue": [j_pista(u.split(":")[-1]) for u in siguen][:20]}
        case ("GET", "me", "player", "devices"):
            uno = {"id": DISPOSITIVO, "is_active": M.activo, "is_restricted": False, "name": M.nombre, "type": "Computer"}
            otro = {"id": CELULAR, "is_active": M.celular, "is_restricted": False, "name": "Celular", "type": "Smartphone"}
            return 200, {"devices": [otro] + [uno] * (M.dentro and M.conexion is not None)}
        case ("PUT", "me", "player", "play"):
            if q.get("device_id") != DISPOSITIVO or not M.conexion or not M.dentro:
                return 404, {"error": {"status": 404, "message": "Device not found", "reason": "DEVICE_NOT_FOUND"}}
            pedido = json.loads(cuerpo or "{}")
            contexto = pedido.get("context_uri", "")
            lista = pistas_de(contexto) if contexto else pedido["uris"]
            desde = pedido.get("offset", {})
            indice = desde.get("position", 0)
            if "uri" in desde:
                if desde["uri"] not in lista:
                    return 404, {"error": {"status": 404, "message": "Track not in context"}}
                indice = lista.index(desde["uri"])
            threading.Timer(M.demora, M.abrir, (contexto, lista, indice, pedido.get("position_ms", 0))).start()
            return 204, None
        case ("POST", "me", "playlists") | ("PUT", "playlists", _) | ("POST" | "DELETE", "playlists", _, "items") if (
            "playlist-modify-private" not in Pruebas.permisos
        ):
            return 403, {"error": {"status": 403, "message": "Insufficient client scope"}}
        case ("POST", "me", "playlists"):
            pedido = json.loads(cuerpo)
            id_ = id_de(f"lista nueva {len(C.listas)}")
            nueva = {"id": id_, "name": pedido["name"], "uri": uri("playlist", id_), "pistas": [], "n": 1}
            C.listas = {id_: nueva} | C.listas
            return 201, j_lista(id_) | {"public": pedido.get("public", True)}
        case ("PUT", "playlists", id_):
            if j_lista(id_)["owner"]["id"] != "bruno":
                return 403, {"error": {"status": 403, "message": "You cannot modify a playlist you don't own."}}
            C.listas[id_]["name"] = json.loads(cuerpo)["name"]
            return 200, None
        case ("POST" | "DELETE", "playlists", id_, "items") if not puede_cambiar(id_):
            return 403, {"error": {"status": 403, "message": "You cannot modify a playlist you don't own."}}
        case ("POST", "playlists", id_, "items"):
            C.listas[id_]["pistas"] += [u.split(":")[-1] for u in json.loads(cuerpo)["uris"]]
            return 201, {"snapshot_id": "AAAB"}
        case ("DELETE", "playlists", id_, "items"):
            fuera = {i["uri"].split(":")[-1] for i in json.loads(cuerpo)["items"]}
            C.listas[id_]["pistas"] = [i for i in C.listas[id_]["pistas"] if i not in fuera]
            return 200, {"snapshot_id": "AAAC"}
        case ("GET", "playlists", id_, "items") if C.listas.get(id_, {"n": 0})["n"] < 0:
            return 404, {"error": {"status": 404, "message": "Resource not found"}}
        case ("GET", "playlists", id_, "items"):
            pistas = C.gustan if uri("playlist", id_) == ME_GUSTA else C.listas[id_]["pistas"]
            return 200, pagina(pistas, lambda i: {"added_at": "2026-01-01T00:00:00Z", "item": j_pista(i)}, q, 50)
        case ("GET", "playlists", id_):
            return 200, j_lista(id_)
        case ("GET", "albums", id_, "tracks"):
            return 200, pagina(C.albumes[id_]["pistas"], lambda i: j_pista(i, False), q, 50)
        case ("GET", "albums", id_):
            return 200, j_album(id_)
        case ("GET", "artists", id_, "albums"):
            suyos = [i for i, a in C.albumes.items() if a["artista"] == id_]
            return 200, pagina(sorted(suyos, key=lambda i: -C.albumes[i]["anio"]), j_album, q, 10)
        case ("GET", "artists", id_):
            return 200, j_artista(id_, True)
        case ("GET", "search"):
            return 200, buscar(q)
    raise Falla(ruta)


def control(ruta, q):
    match ruta.strip("/").split("/")[1:]:
        case ["pedidos"]:
            return Pruebas.pedidos
        case ["olvidar-pedidos"]:
            Pruebas.pedidos = []
        case ["falla"]:
            Pruebas.falla = [int(q["estado"]), int(q.get("veces", 1)), q.get("reintentar")]
        case ["permisos"]:
            Pruebas.permisos = q["son"]
        case ["listas"]:
            return [{"nombre": p["name"], "canciones": [C.pistas[i] for i in p["pistas"]]} for p in C.listas.values()]
        case ["gustan"]:
            return [C.pistas[i]["uri"] for i in C.gustan]
        case ["demora"]:
            Pruebas.demora = float(q["s"])
        case ["emparejar"]:
            M.emparejado = True
            M.entrar()
        case ["internet"]:
            if q["si"] == "1":
                M.con_internet = True
            else:
                M.cortar()
        case ["autoplay"]:
            M.autoplay = q["si"] == "1"
        case ["celular"]:
            M.al_celular()
        case ["motor"]:
            return {
                "pista": C.pistas[M.actual().split(":")[-1]]["name"] if M.lista else "",
                "uri": M.actual(),
                "contexto": M.contexto,
                "indice": M.indice,
                "estado": M.estado(),
                "posicion": M.donde(),
                "volumen": M.volumen,
                "aleatorio": M.aleatorio,
                "repetir": M.repetir,
                "conectado": M.conexion is not None,
                "aqui": M.activo,
                "molestias": M.molestias,
            }
        case ["orden"]:
            M.orden({k: int(v) if v.isdigit() else v for k, v in q.items()})
        case _:
            return {"error": "no existe"}
    return {"bien": True}


class Servidor(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def responder(self, estado, cuerpo=b"", tipo="application/json", **cabeceras):
        self.send_response(estado)
        self.send_header("Content-Type", tipo)
        self.send_header("Content-Length", str(len(cuerpo)))
        for clave, valor in cabeceras.items():
            self.send_header(clave.replace("_", "-"), valor)
        self.end_headers()
        self.wfile.write(cuerpo)

    def objeto(self, estado, objeto):
        self.responder(estado, b"" if objeto is None else json.dumps(objeto, ensure_ascii=False).encode())

    def atender(self):
        cuerpo = self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode()
        partes = urlsplit(self.path)
        _, servidor, ruta = (partes.path + "/").split("/", 2)
        ruta = "/" + ruta.rstrip("/")
        q = {k: v[0] for k, v in parse_qs(partes.query, keep_blank_values=True).items()}
        if servidor == "control":
            with CANDADO:
                return self.objeto(200, control("/control" + ruta, q))
        with CANDADO:
            Pruebas.pedidos.append(f"{self.command} {servidor}{ruta}?{unquote(partes.query)} {cuerpo}".strip())
        if servidor == "accounts.spotify.com":
            return self.cuentas(ruta, q, cuerpo)
        if servidor == "i.scdn.co":
            clave, lado = ruta.rsplit("/", 1)[1].rsplit("-", 1)
            return self.responder(200, caratula(clave, int(lado)), "image/jpeg", Cache_Control="max-age=600")
        if servidor != "api.spotify.com" or not re.match(r"Bearer \S+$", self.headers.get("Authorization", "")):
            return self.objeto(401, {"error": {"status": 401, "message": "No token provided"}})
        time.sleep(Pruebas.demora)
        if Pruebas.falla and Pruebas.falla[1] > 0:
            Pruebas.falla[1] -= 1
            estado, _, reintentar = Pruebas.falla
            extra = {"Retry_After": reintentar} if reintentar else {}
            return self.responder(estado, json.dumps({"error": {"status": estado, "message": "simulada"}}).encode(), **extra)
        try:
            with CANDADO:
                estado, objeto = api(self.command, ruta, q, cuerpo)
        except (Falla, KeyError):
            estado, objeto = 404, {"error": {"status": 404, "message": "Resource not found"}}
        self.objeto(estado, objeto)

    def cuentas(self, ruta, q, cuerpo):
        if ruta == "/authorize":
            # Hace de navegador: la persona acepta y vuelve a la app.
            Pruebas.permisos = q.get("scope", "")
            vuelta = f"{q['redirect_uri']}?code=codigo-de-prueba&state={q['state']}"
            threading.Timer(0.4, lambda: urlopen(vuelta, timeout=5).read()).start()
            return self.responder(200, b"<p>ok</p>", "text/html")
        campos = {k: v[0] for k, v in parse_qs(cuerpo).items()}
        if campos.get("refresh_token") == "revocado":
            return self.objeto(400, {"error": "invalid_grant", "error_description": "Refresh token revoked"})
        self.objeto(
            200,
            {
                "access_token": id_de(str(ahora())) * 5,
                "token_type": "Bearer",
                "scope": "",
                "expires_in": 3600,
                "refresh_token": id_de("renovacion") * 6,
            },
        )

    do_GET = do_POST = do_PUT = do_DELETE = atender


class Hilos(ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, *_):
        pass


class HilosPuente(socketserver.ThreadingTCPServer):
    daemon_threads = allow_reuse_address = True


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--puerto", type=int, default=8900)
    a.add_argument("--tls", nargs=2, metavar=("CERTIFICADO", "CLAVE"))
    a.add_argument("--sin-emparejar", action="store_true")
    a = a.parse_args()
    M.emparejado = not a.sin_emparejar
    servidor = Hilos(("127.0.0.1", a.puerto), Servidor)
    if a.tls:
        contexto = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        contexto.load_cert_chain(*a.tls)
        servidor.socket = contexto.wrap_socket(servidor.socket, server_side=True)
    puente = HilosPuente(("127.0.0.1", a.puerto + 1), Puente)
    threading.Thread(target=puente.serve_forever, daemon=True).start()
    print(f"Spotify de mentira en el puerto {a.puerto}, motor en el {a.puerto + 1}", flush=True)
    servidor.serve_forever()


if __name__ == "__main__":
    main()
