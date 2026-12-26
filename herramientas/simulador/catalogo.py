"""Catálogo inventado para las pruebas: artistas, discos, canciones, listas y carátulas.

Todo es ficticio y las carátulas se dibujan aquí mismo, así no se usa material de nadie.
"""

import hashlib
import io
import math
import random
from functools import lru_cache

from PIL import Image, ImageDraw

LETRAS = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
ME_GUSTA = "spotify:playlist:37i9dQZF1F5p3rmiWPIYgZ"

ARTISTAS = [
    "Los Cururos",
    "Marea Austral",
    "Niebla Costera",
    "Inés Quillay",
    "Trío Arrayán",
    "Banda Ferroviaria",
    "Copihue Eléctrico",
    "Don Ramal y su Conjunto",
    "Las Hualas",
    "Puente Viejo",
    "Teresa Lingue",
    "Club de Lluvia",
    "Salar",
    "Orquesta del Muelle",
    "Cometa Doméstico",
    "Hermanos Notro",
]

DISCOS = [
    ("Kilómetro cero", 2024),
    ("La casa de los volantines", 2019),
    ("Vuelta larga", 2022),
    ("Ruido blanco", 2017),
    ("Todo el mundo duerme", 2025),
    ("Cordillera adentro", 2014),
    ("Domingo sin planes", 2021),
    ("Señales de humo", 2011),
    ("Azul petróleo", 2026),
    ("Cartas al faro", 2008),
    ("Temporal", 2023),
    ("Pan de campo", 1998),
    ("El último ramal", 2016),
    ("Verano corto", 2020),
    ("Piezas para dormir", 2018),
    ("Mapa del agua", 2025),
]

CANCIONES = """Antes de que amanezca|La micro de las siete|Queda la mitad|Sopaipillas pasadas|Luz de patio
Nadie contesta|Veinte cuadras|El perro del vecino|Mar de fondo|Mañana te cuento|Cosas que se guardan
Pasaje sin salida|Cuando pare de llover|Ropa tendida|Tres cucharadas|Balsa|Un día de semana|Cielo de zinc
Baila conmigo, Rosa|Bajada de cerro|Camino a la costa|No era tan tarde|Tierra mojada|Las llaves del auto
Ventana al norte|Aunque sea un rato|Leña verde|Marzo|La vuelta del chincol|Canción para lavar platos
Humo en la cocina|Radio de pilas|Once con pan tostado|Faro apagado|Todas las estaciones|Hasta la otra esquina
Puerto chico|Garúa|Te debo una|Paseo de curso|Sombra y agua|Entre dos cerros|Cuello de lana|Sin apuro
Doce tranvías|Mi abuela sabe|La feria del domingo|Escalera arriba|Nubes bajas|Viento sur""".replace("\n", "|").split("|")

LISTAS = [
    ("Para manejar de noche", 64),
    ("Lunes sin apuro", 38),
    ("Cumbias para cocinar", 112),
    ("Trabajo profundo", 210),
    ("Viaje al sur", 87),
    ("Asado en la casa", 156),
    ("Todo lo que he guardado", 10_000),
    ("Clásicos de la micro", 45),
    ("Para dormir a la guagua", 24),
    ("Descubiertas en 2026", 73),
    ("Correr 5K", 31),
    ("Domingo de limpieza", 58),
    ("Lluvia en la ventana", 42),
    ("Karaoke con los primos", 96),
    ("Por ordenar", 0),
    ("Canciones con nombre de lugar que siempre se me olvidan y quiero tener a mano", 19),
]

PALETAS = [
    ("#1D2F5E", "#F2C879", "#C9234B", "#F4F6FB", "#7086B8"),
    ("#0F4C5C", "#E36414", "#FB8B24", "#F6E7CB", "#5F0F40"),
    ("#2B2D42", "#EF233C", "#EDF2F4", "#8D99AE", "#D90429"),
    ("#355070", "#6D597A", "#B56576", "#E56B6F", "#EAAC8B"),
    ("#264653", "#2A9D8F", "#E9C46A", "#F4A261", "#E76F51"),
    ("#3D348B", "#7678ED", "#F7B801", "#F18701", "#F35B04"),
    ("#582F0E", "#936639", "#C2C5AA", "#656D4A", "#F1EAD8"),
    ("#0B3954", "#BFD7EA", "#FF6663", "#E0FF4F", "#FEFFFE"),
]


def id_de(texto):
    numero = int.from_bytes(hashlib.sha256(texto.encode()).digest(), "big")
    letras = []
    for _ in range(22):
        numero, resto = divmod(numero, 62)
        letras.append(LETRAS[resto])
    return "".join(letras)


def uri(clase, id_):
    return f"spotify:{clase}:{id_}"


def imagenes(id_):
    return [{"url": f"https://i.scdn.co/image/{id_}-{n}", "height": n, "width": n} for n in (640, 300, 64)]


class Catalogo:
    def __init__(self):
        azar = random.Random(20)
        self.artistas = {}
        self.albumes = {}
        self.pistas = {}
        self.listas = {}
        for nombre in ARTISTAS:
            id_ = id_de("artista " + nombre)
            self.artistas[id_] = {"id": id_, "name": nombre, "uri": uri("artist", id_)}
        ids = list(self.artistas)
        for a, artista in enumerate(ids):
            for d in range(3 + a % 4):
                titulo, anio = DISCOS[(a * 3 + d * 5) % len(DISCOS)]
                self._album(azar, artista, titulo, anio - d, 1 if d == 3 else azar.randint(8, 14))
        todas = list(self.pistas)
        self.gustan = azar.sample(todas, min(len(todas), 340))
        for n, (nombre, cuantas) in enumerate(LISTAS):
            id_ = id_de("lista " + nombre)
            pistas = [azar.choice(todas) for _ in range(cuantas)]
            self.listas[id_] = {"id": id_, "name": nombre, "uri": uri("playlist", id_), "pistas": pistas, "n": n}
        self.guardados = azar.sample(list(self.albumes), 34)
        self.seguidos = ids[:14]
        # Una lista que arma Spotify: se puede reproducir, pero no deja ver qué tiene.
        id_ = id_de("lista de Spotify")
        pistas = azar.sample(todas, 30)
        self.listas[id_] = {"id": id_, "name": "Mezcla de la semana", "uri": uri("playlist", id_), "pistas": pistas, "n": -1}

    def _album(self, azar, artista, titulo, anio, canciones):
        id_ = id_de(f"album {artista} {titulo}")
        if id_ in self.albumes:
            return
        album = {"id": id_, "name": titulo, "uri": uri("album", id_), "anio": anio, "artista": artista, "pistas": []}
        self.albumes[id_] = album
        for numero, nombre in enumerate(azar.sample(CANCIONES, canciones), 1):
            otro = azar.choice(list(self.artistas)) if azar.random() < 0.12 else None
            p = id_de(f"pista {id_} {numero}")
            self.pistas[p] = {
                "id": p,
                "name": nombre,
                "uri": uri("track", p),
                "ms": azar.randint(125_000, 340_000),
                "artistas": [artista] + ([otro] if otro and otro != artista else []),
                "album": id_,
                "numero": numero,
                "explicita": azar.random() < 0.08,
                "disponible": azar.random() > 0.02,
            }
            album["pistas"].append(p)


# ---- Carátulas ---------------------------------------------------------------------------------


def _circulos(d, azar, c, n):
    x, y = azar.uniform(0.2, 0.8) * n, azar.uniform(0.2, 0.8) * n
    for i, r in enumerate(range(10, 1, -1)):
        r = r * n * 0.08
        d.ellipse((x - r, y - r, x + r, y + r), fill=c[i % 4 + 1])


def _franjas(d, azar, c, n):
    alto = n / 9
    for i in range(9):
        if i % 2:
            corrido = azar.uniform(0, n * 0.6)
            d.rectangle((corrido, i * alto, n, (i + 1) * alto), fill=c[i // 2 % 4 + 1])


def _cuartos(d, azar, c, n):
    lado = n / 4
    for i in range(4):
        for j in range(4):
            x, y = i * lado, j * lado
            d.rectangle((x, y, x + lado, y + lado), fill=c[azar.randrange(5)])
            giro = azar.randrange(4)
            ox, oy = x - lado * (giro in (1, 2)), y - lado * (giro in (2, 3))
            d.pieslice((ox, oy, ox + 2 * lado, oy + 2 * lado), 180 - 90 * giro if giro % 2 else 180 + 90 * giro,
                       270 - 90 * giro if giro % 2 else 270 + 90 * giro, fill=c[azar.randrange(5)])


def _horizonte(d, azar, c, n):
    sol = azar.uniform(0.3, 0.7) * n
    d.ellipse((sol - n * 0.22, n * 0.2, sol + n * 0.22, n * 0.64), fill=c[1])
    for i in range(4):
        base = n * (0.55 + i * 0.12)
        puntos = [(x, base + math.sin(x / n * 5 + i * 1.7) * n * 0.05) for x in range(0, n + 16, 16)]
        d.polygon([(0, n), *puntos, (n, n)], fill=c[(i + 2) % 5])


def _triangulos(d, azar, c, n):
    lado = n / 5
    for i in range(5):
        for j in range(5):
            x, y = i * lado, j * lado
            if azar.random() < 0.75:
                d.polygon([(x, y), (x + lado, y), (x, y + lado)] if azar.random() < 0.5 else
                          [(x + lado, y), (x + lado, y + lado), (x, y + lado)], fill=c[azar.randrange(1, 5)])


def _puntos(d, azar, c, n):
    paso = n / 7
    for i in range(7):
        for j in range(7):
            r = paso * (0.12 + 0.34 * abs(math.sin(i * 0.6 + j * 0.45)))
            x, y = (i + 0.5) * paso, (j + 0.5) * paso
            d.ellipse((x - r, y - r, x + r, y + r), fill=c[1 + (i * j) % 4])


def _retrato(d, azar, c, n):
    d.ellipse((n * 0.1, n * 0.62, n * 0.9, n * 1.4), fill=c[2])
    d.ellipse((n * 0.32, n * 0.2, n * 0.68, n * 0.7), fill=c[4])
    d.pieslice((n * 0.27, n * 0.12, n * 0.73, n * 0.62), 180, 360, fill=c[1])


ESTILOS = [_circulos, _franjas, _cuartos, _horizonte, _triangulos, _puntos]


@lru_cache(maxsize=256)
def caratula(clave, lado):
    """`clave` es el identificador de lo que representa; los artistas llevan un retrato."""
    semilla = int.from_bytes(hashlib.md5(clave.encode()).digest()[:4], "big")
    azar = random.Random(semilla)
    colores = list(PALETAS[semilla % len(PALETAS)])
    imagen = Image.new("RGB", (640, 640), colores[0])
    estilo = _retrato if clave.startswith("art") else ESTILOS[(semilla >> 5) % len(ESTILOS)]
    estilo(ImageDraw.Draw(imagen), azar, colores, 640)
    salida = io.BytesIO()
    imagen.resize((lado, lado), Image.LANCZOS).save(salida, "JPEG", quality=88)
    return salida.getvalue()
