"""Hace del celular: pregunta en la red quién es un equipo de Spotify Connect y cuenta quién contesta y cómo."""

import socket
import struct
import sys
import time

yo, forma = sys.argv[1], sys.argv[2]
GRUPO = "224.0.0.251"


def leer(b, i):
    partes, salto = [], None
    while b[i]:
        if b[i] & 0xC0 == 0xC0:
            salto = i + 2 if salto is None else salto
            i = (b[i] & 0x3F) << 8 | b[i + 1]
            continue
        partes.append(b[i + 1 : i + 1 + b[i]].decode("utf8", "replace"))
        i += 1 + b[i]
    return ".".join(partes), i + 1 if salto is None else salto


nombre = b"".join(bytes([len(p)]) + p for p in (b"_spotify-connect", b"_tcp", b"local")) + b"\0"
clase = 0x8001 if forma == "directa" else 1
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("", 0 if forma == "antigua" else 5353))
s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton(GRUPO) + socket.inet_aton(yo))
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(yo))
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 0)
visto = set()
for vuelta in range(3):
    s.sendto(struct.pack(">6H", 0, 0, 1, 0, 0, 0) + nombre + struct.pack(">2H", 12, clase), (GRUPO, 5353))
    fin = time.time() + 1.5
    while time.time() < fin:
        s.settimeout(max(0.05, fin - time.time()))
        try:
            b, de = s.recvfrom(9000)
        except TimeoutError:
            break
        _, banderas, q, a, n, d = struct.unpack(">6H", b[:12])
        if not banderas & 0x8000 or b"_spotify-connect" not in b:
            continue
        i = 12
        for _ in range(q):
            _, i = leer(b, i)
            i += 4
        for _ in range(a + n + d):
            cual, i = leer(b, i)
            tipo, _, ttl, largo = struct.unpack(">2HIH", b[i : i + 10])
            i += 10
            v = b[i : i + largo]
            if tipo == 12:
                v = "PTR " + leer(b, i)[0]
            elif tipo == 33:
                v = f"SRV puerto {struct.unpack('>H', v[4:6])[0]} en {leer(b, i + 6)[0]}"
            elif tipo == 16:
                v = f"TXT {v}"
            elif tipo == 1:
                v = "A " + socket.inet_ntoa(v)
            elif tipo == 28:
                v = "AAAA " + socket.inet_ntop(socket.AF_INET6, v)
            else:
                v = f"tipo {tipo}"
            i += largo
            if (de, cual, v) not in visto:
                visto.add((de, cual, v))
                print(f"    {de[0]}:{de[1]} | {cual} | {v} | ttl {ttl}")
print(f"  pregunta {forma}: {'contesta' if visto else 'NADIE CONTESTA'}")
