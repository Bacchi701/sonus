#!/bin/sh
# Usa Sonus dentro de otra distribución, en Wayland y en X11, y le hace bajar el motor de Spotify de verdad.
# Corre como administrador en un contenedor recién creado, con lo compilado en la carpeta `sonus`:
#   docker run --rm --init --shm-size 512m --cap-add SYS_NICE --cap-add SYS_PTRACE -v "$PWD:$PWD" -w "$PWD" \
#     fedora:latest sh herramientas/probar-distribucion.sh
set -eu

. /etc/os-release
echo "$PRETTY_NAME"
case "$ID ${ID_LIKE:-}" in
    *arch*)
        pacman -Syu --noconfirm --needed sudo curl iproute2 procps-ng systemd dbus desktop-file-utils \
            xorg-server-xvfb xorg-xdpyinfo xorg-xwininfo xorg-setxkbmap xorg-xkbcomp xdotool xclip wl-clipboard sway openbox \
            python python-dbus python-gobject python-pillow fontconfig noto-fonts noto-fonts-cjk noto-fonts-emoji
        ;;
    *fedora*)
        dnf install -y --setopt=install_weak_deps=False sudo curl iproute procps-ng systemd dbus-daemon \
            desktop-file-utils xorg-x11-server-Xvfb xdpyinfo xwininfo setxkbmap xkbcomp xdotool xclip wl-clipboard sway openbox \
            python3 python3-dbus python3-gobject-base python3-pillow fontconfig google-noto-sans-vf-fonts \
            google-noto-sans-cjk-vf-fonts google-noto-color-emoji-fonts
        ;;
    *suse*)
        zypper --non-interactive install --no-recommends sudo curl iproute2 procps systemd dbus-1 dbus-1-daemon \
            desktop-file-utils xorg-x11-server-Xvfb xdpyinfo xwininfo setxkbmap xkbcomp xdotool xclip wl-clipboard sway openbox \
            python3 python3-dbus-python python3-gobject python3-Pillow fontconfig noto-sans-fonts \
            google-noto-sans-cjk-fonts google-noto-coloremoji-fonts
        ;;
    *debian* | *ubuntu*)
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        apt-get install -y -qq --no-install-recommends sudo curl ca-certificates iproute2 procps systemd dbus \
            desktop-file-utils xvfb x11-utils x11-xkb-utils xdotool xclip wl-clipboard sway openbox python3 python3-dbus \
            python3-gi python3-pil fontconfig fonts-noto-core fonts-noto-cjk fonts-noto-color-emoji
        ;;
    *)
        echo "No sé instalar programas en $ID" >&2
        exit 1
        ;;
esac > /tmp/paquetes.log 2>&1 || { tail -40 /tmp/paquetes.log; exit 1; }

# Una persona cualquiera, dueña de los archivos del repositorio, que puede instalar programas.
useradd -m -u "$(stat -c %u .)" persona
echo 'persona ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/persona

usar() { # usar <carpeta> <pasos> [argumentos…]
    carpeta=$1 pasos=$2; shift 2
    sudo -u persona -H python3 -B herramientas/medir_linux.py --app sonus/simulacion/Sonus \
        --motor sonus/simulacion/soloist_simulado --publicada sonus/Sonus --salida "medicion-linux/$carpeta" \
        --rapido --pasos "$pasos" "$@"
}
todos=recorrido,inicio,celular,cortes,sin_bandeja,instalacion,borrar
estado=0
echo '=== Wayland ==='; usar wayland "$todos,motor" || estado=1
echo '=== X11 ==='; usar x11 "$todos" --x11 || estado=1
exit $estado
