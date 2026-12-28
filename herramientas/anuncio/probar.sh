#!/bin/bash
# Un equipo con CachyOS de verdad (systemd, avahi, resolved y ufw) y otro que hace de celular, en la misma red.
set -u
aqui=$(dirname "$(readlink -f "$0")")
dentro() { docker exec pc "$@"; }
titulo() { echo; echo "=================== $*"; }

docker network create --subnet 192.168.1.0/24 casa > /dev/null
docker run -d --name pc --hostname cachyos --network casa --ip 192.168.1.5 --privileged --cgroupns=private \
  --tmpfs /run --tmpfs /tmp cachyos/cachyos:latest /usr/lib/systemd/systemd > /dev/null
yo=$(ip -4 -o a | sed -n 's/.*inet \(192\.168\.1\.[0-9]*\).*/\1/p')
puente=$(ip -4 -o a | sed -n 's/^[0-9]*: \([^ ]*\) .*inet 192\.168\.1\..*/\1/p')
echo "el celular es $yo, por $puente"
sleep 4
dentro systemctl is-system-running
dentro sh -c 'pacman -Sy --noconfirm --needed avahi ufw iproute2 cachyos-settings > /tmp/p.log 2>&1 || tail -5 /tmp/p.log; pacman -Q avahi ufw systemd cachyos-settings'
dentro sh -c 'cat /usr/lib/systemd/resolved.conf.d/*.conf /etc/systemd/resolved.conf.d/*.conf 2>/dev/null; grep -v "^#" /etc/systemd/resolved.conf; useradd -m persona'

curl -sS -o /tmp/motor.tar.gz https://soloist-builds.spotifycdn.com/soloist_release_x86_64.tar.gz
mkdir -p /tmp/motor && tar -xzf /tmp/motor.tar.gz -C /tmp/motor
docker cp -q "$(find /tmp/motor -type f -name soloist)" pc:/usr/local/bin/soloist
dentro sh -c 'chmod 755 /usr/local/bin/soloist; soloist --version; ldd /usr/local/bin/soloist | grep "not found"'

cat > /tmp/encender.sh <<'DENTRO'
pkill -x soloist; sleep 1
mkdir -p ~/datos ~/cache
[ -e ~/datos/credentials/api_key ] || echo clave-falsa-solo-para-probar | soloist setup-api-key -D ~/datos
(setsid soloist -n Sonus --integrator-name chincol -D ~/datos -C ~/cache -z 100 -w 127.0.0.1:0 -i 50 --volume-normalization normal > ~/motor.log 2>&1 &)
sleep 6
DENTRO
docker cp -q /tmp/encender.sh pc:/encender.sh
encender() { docker exec -u persona pc bash /encender.sh; }
puerto() { dentro ss -lntp | awk '/soloist/ && $4 !~ /^127/ {sub(/.*:/,"",$4); print $4; exit}'; }
mirar() {
  titulo "$1"
  dentro sh -c 'ss -lunp | grep 5353; systemctl is-active avahi-daemon systemd-resolved ufw | tr "\n" " "; echo'
  for forma in normal directa antigua; do sudo python3 "$aqui/celular.py" "$yo" $forma; done
  echo "  getInfo: $(curl -sS -m 4 "http://192.168.1.5:$(puerto)/zc?action=getInfo" 2>&1 | tr -d '\n' | grep -o '"remoteName"[^,]*\|timed out\|refused')"
}

sudo tcpdump -i "$puente" -n -l -v udp port 5353 > /tmp/red.txt 2>/dev/null &
dentro systemctl stop avahi-daemon.socket avahi-daemon systemd-resolved 2>/dev/null
encender; mirar "solo el motor"
dentro systemctl start avahi-daemon; sleep 3; mirar "avahi se enciende después"
encender; mirar "avahi ya estaba, como en un equipo de verdad"
dentro systemctl start systemd-resolved; sleep 2; dentro resolvectl mdns eth0 yes; sleep 1
encender; mirar "avahi y resolved ya estaban"
dentro sh -c 'ufw default deny incoming; ufw default allow outgoing; ufw --force enable' | tail -1
encender; mirar "además con ufw"
dentro ufw allow "$(puerto)/tcp"; mirar "con el puerto abierto en ufw"

titulo "lo que ve avahi desde el mismo equipo"
dentro timeout 6 avahi-browse -rpt _spotify-connect._tcp
titulo "la orden para salir del paso"
docker exec pc sh -c "(setsid avahi-publish-service Sonus _spotify-connect._tcp $(puerto) CPath=/zc VERSION=1.0 Stack=SP > /tmp/pub.log 2>&1 &)"
sleep 3; dentro cat /tmp/pub.log; mirar "con avahi-publish-service"
titulo "registro del motor"
docker exec -u persona pc sh -c 'cat ~/motor.log' | head -60
titulo "la red, primeros paquetes"
sudo pkill tcpdump; head -c 9000 /tmp/red.txt
