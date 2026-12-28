"""Los servidores de Spotify, de mentira, para la app que se publica: esa solo habla cifrado y con ellos.

Atiende con TLS en 127.0.0.2 y le pasa cada petición al simulador. Así se usa y se mide, sin una cuenta, el mismo
archivo que descarga la gente, desde el navegador hasta la música. Conviene hacerlo en un contenedor desechable, porque
ahí los nombres de Spotify tienen que llevar a este equipo y hay que confiar en un certificado propio:

    echo "127.0.0.2 api.spotify.com accounts.spotify.com i.scdn.co soloist-builds.spotifycdn.com" >> /etc/hosts
    python3 spotify.py --puerto 8900 --sin-emparejar
    python3 publicada.py --simulador 8900 --tls cert.pem clave.pem --motor /ruta/soloist_simulado

El certificado tiene que nombrar a esos cuatro. Para emparejar: `curl http://127.0.0.1:8900/control/emparejar`.
"""

import argparse
import io
import ssl
import tarfile
import time
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlencode, urlsplit

PASAN = ("authorization", "content-type", "accept", "retry-after", "cache-control")


def paquete():
    """El que publica Spotify trae el programa y sus licencias. Aquí el programa solo llama al motor simulado."""
    motor = f"""#!/bin/sh
[ "$1" = --version ] && {{ echo 'soloist 2 build {int(time.time())} (de mentira)'; exit; }}
SONUS_SIMULACION=http://127.0.0.1:{A.simulador} exec '{A.motor}' "$@"
"""
    salida = io.BytesIO()
    with tarfile.open(fileobj=salida, mode="w:gz", format=tarfile.USTAR_FORMAT) as t:
        for nombre, texto in (("soloist", motor), ("THIRD_PARTY_LICENSES.txt", "licencias")):
            ficha = tarfile.TarInfo(nombre)
            ficha.size = len(texto.encode())
            t.addfile(ficha, io.BytesIO(texto.encode()))
    return salida.getvalue()


class Servidor(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def responder(self, estado, cuerpo, cabeceras):
        self.send_response(estado)
        for clave, valor in cabeceras:
            self.send_header(clave, valor)
        self.send_header("Content-Length", str(len(cuerpo)))
        self.end_headers()
        self.wfile.write(cuerpo)

    def atender(self):
        cuerpo = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        servidor = self.headers["Host"].split(":")[0]
        print(time.strftime("%H:%M:%S"), servidor, self.command, self.path, self.headers.get("User-Agent"), flush=True)
        if servidor == "soloist-builds.spotifycdn.com":
            return self.responder(200, paquete(), [])
        partes = urlsplit(self.path)
        if servidor == "accounts.spotify.com" and partes.path == "/authorize":
            return self.pedir_permiso({c: v[0] for c, v in parse_qs(partes.query).items()})
        c = HTTPConnection("127.0.0.1", A.simulador, timeout=30)
        mias = {c: v for c, v in self.headers.items() if c.lower() in PASAN}
        c.request(self.command, f"/{servidor}{self.path}", cuerpo or None, mias)
        r = c.getresponse()
        self.responder(r.status, r.read(), [(c, v) for c, v in r.getheaders() if c.lower() in PASAN])

    def pedir_permiso(self, q):
        vuelta = f"{q['redirect_uri']}?{urlencode({'code': 'codigo-de-prueba', 'state': q['state']})}"
        pagina = f"<title>Entrar</title><h1>Spotify de mentira</h1><p>{q['scope']}</p><a href='{vuelta}'>Aceptar</a>"
        self.responder(200, pagina.encode(), [("Content-Type", "text/html; charset=utf-8")])

    do_GET = do_POST = do_PUT = do_DELETE = atender


def main():
    global A
    a = argparse.ArgumentParser()
    a.add_argument("--simulador", type=int, default=8900)
    a.add_argument("--tls", nargs=2, metavar=("CERTIFICADO", "CLAVE"), required=True)
    a.add_argument("--motor", required=True, help="el motor simulado, como lo ve la app")
    A = a.parse_args()
    contexto = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    contexto.load_cert_chain(*A.tls)
    servidor = ThreadingHTTPServer(("127.0.0.2", 443), Servidor)
    servidor.daemon_threads = True
    servidor.socket = contexto.wrap_socket(servidor.socket, server_side=True, do_handshake_on_connect=False)
    servidor.serve_forever()


if __name__ == "__main__":
    main()
