#!/usr/bin/env bash
# Descarga Soloist de Spotify para Linux, mira qué necesita y mide su memoria sin iniciar sesión.
# No guarda ni publica el binario.
set -u

titulo() { printf '\n=== %s ===\n' "$1"; }

raiz=$(mktemp -d "${RUNNER_TEMP:-/tmp}/medir-soloist.XXXXXX")
trap 'pkill -u "$(id -u)" -x soloist 2>/dev/null; rm -rf "$raiz"' EXIT
app=$raiz/app datos=$raiz/datos cache=$raiz/cache
mkdir -p "$app" "$datos" "$cache"

# Memoria de cada proceso de Soloist: privada, repartida (PSS) y total residente, en MB.
memoria() {
    titulo "$1"
    for p in $(pgrep -x soloist); do
        awk -v p="$p" -v tipo="$(tr '\0' ' ' < "/proc/$p/cmdline" | grep -q crashpad && echo avisos || echo motor)" \
            -v hilos="$(ls "/proc/$p/task" | wc -l)" '
            /^Rss:/ {r=$2} /^Pss:/ {t=$2} /^Pss_Anon:/ {a=$2} /^Pss_File:/ {f=$2} /^Pss_Shmem:/ {s=$2}
            /^Private_/ {u+=$2} /^Swap:/ {w=$2}
            END {printf "%-6s pid %-7s privada %6.1f | repartida %6.1f (propia %.1f, archivos %.1f, compartida %.1f) | residente %6.1f | swap %.1f | hilos %s\n",
                 tipo, p, u/1024, t/1024, a/1024, f/1024, s/1024, r/1024, w/1024, hilos}' "/proc/$p/smaps_rollup"
    done
}

titulo 'Sistema'
uname -srm; . /etc/os-release; echo "$PRETTY_NAME"; ldd --version | head -1

titulo 'Descarga'
url=https://soloist-builds.spotifycdn.com/soloist_release_x86_64.tar.gz
curl -fsS --proto '=https' -D "$raiz/cabeceras" -o "$raiz/soloist.tar.gz" "$url" || exit 1
grep -iE '^(HTTP|content-length|last-modified|etag|content-type|cache-control)' "$raiz/cabeceras"
stat -c '%s bytes' "$raiz/soloist.tar.gz"; sha256sum < "$raiz/soloist.tar.gz"
tar -tvzf "$raiz/soloist.tar.gz"
tar -xzf "$raiz/soloist.tar.gz" -C "$app" --no-same-owner
exe=$app/soloist

titulo 'Qué necesita del sistema'
file "$exe"
readelf -d "$exe" | grep -E 'NEEDED|RPATH|RUNPATH|FLAGS'
readelf -lW "$exe" | grep -E 'GNU_STACK|GNU_RELRO|INTERP|interpreter'
for v in GLIBC GLIBCXX CXXABI GCC LIBATOMIC; do
    printf '%s: ' "$v"
    readelf -V "$exe" | grep -oE "\b${v}_[0-9.]+" | sort -uV | tail -1
done
echo 'Símbolos de las versiones más nuevas de glibc:'
readelf --dyn-syms -W "$exe" | grep -oE '[A-Za-z0-9_]+@GLIBC_2\.(3[2-9]|4[0-9])' | sort -u -t@ -k2V | tail -20
echo 'Bibliotecas que nombra por dentro:'
strings -n 6 "$exe" | grep -E '^lib[A-Za-z0-9_.+-]+\.so(\.[0-9]+)*$' | sort -u

titulo 'En otras distribuciones'
if command -v docker > /dev/null; then
    for i in debian:12 debian:13 ubuntu:22.04 ubuntu:24.04 ubuntu:26.04 fedora:latest archlinux:latest \
             cachyos/cachyos:latest opensuse/tumbleweed:latest opensuse/leap:16.0 linuxmintd/mint22-amd64:latest; do
        printf '\n%s\n' "--- $i"
        docker run --rm --network none -v "$app:/s:ro" "$i" sh -c '
            ldd --version 2>&1 | head -1
            /s/soloist --version 2>&1 | head -5
            ldd /s/soloist 2>&1 | grep -E "not found" | sort -u' 2>&1 | grep -vE 'Pulling|Waiting|Verifying|Download|Pull|Digest|Status|Already'
        docker rmi -f "$i" > /dev/null 2>&1
    done
fi

titulo 'Paquetes de audio'
sudo apt-get -qq update > /dev/null 2>&1
sudo apt-get -qq install -y pipewire pipewire-bin wireplumber libpipewire-0.3-0t64 libpulse0 libatomic1 pipewire-pulse pulseaudio-utils strace > /dev/null 2>&1
ldd "$exe"

titulo 'Versión y ayuda'
"$exe" --version; echo "código de salida $?"
"$exe" --help; echo "código de salida $?"

titulo 'Guardar una clave falsa por la entrada estándar'
echo 'clave-falsa-solo-para-medir' | "$exe" setup-api-key -D "$datos"; echo "código de salida $?"
find "$datos" -printf '%M %s %P\n'

antes=() # Con qué se abre, si no es directamente.
arrancar() { # arrancar <registro> [argumentos…]
    local registro=$1; shift
    "${antes[@]}" "$exe" -n Prueba-CI --integrator-name prueba-ci -D "$datos" -C "$cache" -z 0 -w 127.0.0.1:0 "$@" \
        > "$registro" 2>&1 < /dev/null &
    motor=$!
}

titulo 'Arranque sin ningún servidor de sonido'
export XDG_RUNTIME_DIR=$raiz/run; mkdir -m 700 "$XDG_RUNTIME_DIR"
arrancar "$raiz/sin-sonido.txt" -v
sleep 8
if kill -0 $motor 2>/dev/null; then echo 'sigue encendido'; memoria 'Sin sonido, 8 segundos'; kill $motor; fi
wait $motor; echo "código de salida $?"
head -60 "$raiz/sin-sonido.txt"
find "$datos" -printf '%M %s %P\n'

titulo 'PipeWire con una salida de mentira'
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --nofork --nopidfile > /dev/null 2>&1 &
sleep 1
pipewire > "$raiz/pw.txt" 2>&1 & sleep 1
wireplumber > "$raiz/wp.txt" 2>&1 & sleep 2
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=nada media.class=Audio/Sink object.linger=true audio.position=[FL FR] }' | head -3
sleep 1; pw-cli ls Node | grep -E 'node.name|media.class'

rm -rf "$datos/ws.port"
arrancar "$raiz/salida.txt" -v
inicio=$(date +%s)
for s in 3 10 30 60; do
    while [ $(($(date +%s) - inicio)) -lt "$s" ] && kill -0 $motor 2>/dev/null; do sleep 0.25; done
    kill -0 $motor 2>/dev/null || { wait $motor; echo "Soloist terminó con código $?"; break; }
    memoria "A los $s segundos"
done

titulo 'Procesos'
ps -o pid,ppid,pgid,stat,etime,time,args -C soloist

titulo 'Archivos que crea'
find "$datos" "$cache" -printf '%M %8s %p\n' | sed "s#$raiz#.#"
for n in ws.addr ws.port soloist.pid; do [ -f "$datos/$n" ] && echo "$n = $(cat "$datos/$n")"; done

titulo 'Puertos'
sudo ss -lntup | grep -E 'Netid|soloist'

titulo 'Bibliotecas cargadas'
awk '$6 ~ /\// {print $6}' "/proc/$motor/maps" | sort -u | sed "s#$raiz#.#"

titulo 'WebSocket'
python3 - "$(cat "$datos/ws.port")" <<'PY'
import base64, os, socket, struct, sys, time
s = socket.create_connection(('127.0.0.1', int(sys.argv[1])), 5)
clave = base64.b64encode(os.urandom(16)).decode()
s.sendall(f'GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {clave}\r\nSec-WebSocket-Version: 13\r\n\r\n'.encode())
print(s.recv(4096).decode(errors='replace'))
for orden in ('get_auth_state', 'get_state', 'get_queue'):
    d = f'{{"type":"command","command":"{orden}"}}'.encode()
    m = os.urandom(4)
    s.sendall(bytes([0x81, 0x80 | len(d)]) + m + bytes(b ^ m[i % 4] for i, b in enumerate(d)))
s.settimeout(3)
try:
    while True:
        print('<-', s.recv(65536)[2:].decode(errors='replace'))
except TimeoutError:
    pass
time.sleep(1)
PY
memoria 'Con un cliente que se fue'

titulo 'Veces que despierta en 10 segundos'
despiertos() { cat /proc/$motor/task/*/status | awk '/ctxt_switches/ {n+=$2} END {print n}'; }
d0=$(despiertos)
cpu() { awk '{print $14+$15}' "/proc/$motor/stat"; }
c0=$(cpu); sleep 10
echo "$((($(despiertos) - d0) / 10)) por segundo, $(($(cpu) - c0)) centésimas de CPU en 10 s"

titulo 'Cierre ordenado con SIGTERM'
t0=$(date +%s%N); kill -TERM $motor; wait $motor; c=$?; t1=$(date +%s%N)
echo "código $c en $(((t1 - t0) / 1000000)) ms"
sleep 1; pgrep -ax soloist || echo 'no queda ningún proceso'

titulo 'Si matan a la app de golpe'
arrancar "$raiz/golpe.txt"; sleep 3; kill -KILL $motor; wait $motor 2>/dev/null; sleep 1
pgrep -ax soloist | sed "s#$raiz#.#" || echo 'no queda ningún proceso'
pkill -x soloist

titulo 'Una segunda copia con la misma carpeta'
arrancar "$raiz/uno.txt"; uno=$motor; sleep 3
timeout 8 "$exe" -n Otra --integrator-name prueba-ci -D "$datos" -C "$cache" -z 0 -w 127.0.0.1:0 2>&1 | tail -5
echo "código de salida ${PIPESTATUS[0]}"
kill $uno; wait $uno

titulo 'Con páginas grandes siempre, como viene en CachyOS'
# El vigilante de errores de la copia anterior tarda un poco en soltar la carpeta.
esperar_carpeta() { for _ in $(seq 50); do pgrep -x soloist > /dev/null || return; sleep 0.2; done; pkill -KILL -x soloist; sleep 1; }
grandes=/sys/kernel/mm/transparent_hugepage/enabled
cat $grandes; echo always | sudo tee $grandes
esperar_carpeta
arrancar "$raiz/grandes.txt"; sleep 15; memoria 'Con páginas grandes'; kill $motor || cat "$raiz/grandes.txt"; wait $motor
esperar_carpeta
antes=(python3 -c 'import ctypes, os, sys; ctypes.CDLL(None).prctl(41, 1, 0, 0, 0); os.execv(sys.argv[1], sys.argv[1:])')
arrancar "$raiz/chicas.txt"; sleep 15; memoria 'Con el permiso apagado para Soloist'; kill $motor; wait $motor

titulo 'Pedirle al núcleo que recupere lo que no usa'
# Como lo haría la app: Soloist va en un grupo propio dentro de la sesión, se mira qué toca durante un rato y se
# recupera lo demás. Primero solo lo que es copia del disco y después también sus datos.
sudo loginctl enable-linger "$(id -un)"
sesion=/run/user/$(id -u)
for _ in $(seq 50); do [ -S "$sesion/bus" ] && break; sleep 0.2; done
free -m; swapon --show
lista() { cat "$grupo/cgroup.procs"; }
suma() { for p in $(lista); do awk -v c="^$1:" '$0 ~ c {print $2}' "/proc/$p/smaps_rollup"; done | awk '{n+=$1} END {print n+0}'; }
estado() {
    printf '%-28s repartida %6d kB (archivos %d) | cuenta del grupo %6d kB | lecturas del disco %s\n' "$1" "$(suma Pss)" "$(suma Pss_File)" \
        $(($(cat "$grupo/memory.current") / 1024)) "$(awk '$1 == "pgmajfault" {print $2}' "$grupo/memory.stat")"
}
generaciones=/sys/kernel/mm/lru_gen/enabled # La otra manera de elegir qué soltar, que CachyOS y Arch traen encendida.
echo "generaciones: $(cat $generaciones)"
for modo in 'swappiness=0' 'swappiness=0 otra' ''; do
    if [ "${modo#* }" = otra ]; then
        modo=${modo% *}
        [ "$(cat $generaciones)" = 0x0000 ] && otra=7 || otra=0
        echo $otra | sudo tee $generaciones > /dev/null
        echo "Ahora con las generaciones en $(cat $generaciones)"
    fi
    esperar_carpeta
    fincore "$exe"
    # Lo que ya estaba leído del disco cuenta para otro grupo: se suelta para que lo lea este.
    dd if="$exe" iflag=nocache count=0 of=/dev/null status=none
    fincore "$exe"
    antes=(env XDG_RUNTIME_DIR="$sesion" DBUS_SESSION_BUS_ADDRESS="unix:path=$sesion/bus"
        systemd-run --user --scope --quiet --collect -- env XDG_RUNTIME_DIR="$raiz/run")
    arrancar "$raiz/grupo.txt"; sleep 15
    grupo=/sys/fs/cgroup$(cut -d: -f3 /proc/$motor/cgroup)
    echo "$grupo (${modo:-con el intercambio}): $(lista | tr '\n' ' ')"
    grep -E '^(anon|file|kernel|file_mapped|swapcached) ' "$grupo/memory.stat" | tr '\n' ' '; echo
    estado 'Antes'
    for p in $(lista); do echo 1 > "/proc/$p/clear_refs"; done
    sleep 5
    usado=$(suma Referenced); todo=$(suma Rss)
    echo "en 5 segundos toca $usado kB de $todo"
    estado 'Tras mirar'
    pedido="$(((todo - usado) * 1024))${modo:+ $modo}"
    t0=$(date +%s%N); echo "$pedido" > "$grupo/memory.reclaim"; echo "pide «$pedido»: código $? en $((($(date +%s%N) - t0) / 1000)) µs"
    estado 'Recién recuperada'
    for s in 5 25 30; do sleep $s; estado "$s segundos más"; done
    memoria 'Al final'
    kill $motor; wait $motor; echo "código de salida $?"
done
antes=()

titulo 'Solo con PulseAudio'
pkill -x wireplumber; pkill -x pipewire; sleep 1
sudo apt-get -qq install -y pulseaudio > /dev/null 2>&1
pulseaudio --daemonize=yes --exit-idle-time=-1 -n -L 'module-null-sink' -L 'module-native-protocol-unix' 2>&1 | tail -2
sleep 2; pactl info 2>&1 | grep -E 'Server (Name|String)|Default Sink'
arrancar "$raiz/pulse.txt" -v; sleep 8
if kill -0 $motor 2>/dev/null; then echo 'sigue encendido'; memoria 'Con PulseAudio, 8 segundos'; kill $motor; fi
wait $motor; echo "código de salida $?"
grep -iE 'pulse|pipewire|audio|sink' "$raiz/pulse.txt" | head -20

titulo 'Salida de Soloist con PipeWire'
head -120 "$raiz/salida.txt" | sed "s#$raiz#.#"
