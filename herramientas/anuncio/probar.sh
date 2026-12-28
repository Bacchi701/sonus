#!/bin/bash
# Un CachyOS entero (systemd y ufw) con el motor de Spotify, y otro equipo que hace de celular en la misma red. Prueba la
# orden que da Sonus para el cortafuegos, incluso apagando el equipo antes de que se cierre sola.
set -u
fallas=0
dentro() { docker exec pc "$@"; }
comprobar() { if eval "$2"; then echo "bien: $1"; else echo "FALLA: $1"; fallas=1; fi; }

docker network create --subnet 192.168.1.0/24 casa > /dev/null
docker run -d --name pc --hostname cachyos --network casa --ip 192.168.1.5 --privileged --cgroupns=private \
  --tmpfs /run --tmpfs /tmp cachyos/cachyos:latest /usr/lib/systemd/systemd > /dev/null
sleep 4
dentro sh -c 'pacman -Sy --noconfirm --needed ufw fish iproute2 sudo > /tmp/p.log 2>&1 || tail -5 /tmp/p.log; pacman -Q ufw iptables systemd fish; iptables --version'
curl -sS -o /tmp/motor.tar.gz https://soloist-builds.spotifycdn.com/soloist_release_x86_64.tar.gz
mkdir -p /tmp/motor && tar -xzf /tmp/motor.tar.gz -C /tmp/motor
docker cp -q "$(find /tmp/motor -type f -name soloist)" pc:/usr/local/bin/soloist
dentro sh -c 'useradd -m persona; chmod 755 /usr/local/bin/soloist; soloist --version'
encender() {
  docker exec -u persona pc sh -c 'mkdir -p ~/datos ~/cache; [ -e ~/datos/credentials/api_key ] || echo clave-falsa-solo-para-probar | soloist setup-api-key -D ~/datos
    (setsid soloist -v -n Sonus --integrator-name chincol -D ~/datos -C ~/cache -z 100 -w 127.0.0.1:0 -i 50 --volume-normalization off > ~/motor.log 2>&1 &)'
  sleep 6
  puerto=$(dentro ss -lntp | awk '/soloist/ && $4 !~ /^127/ {sub(/.*:/,"",$4); print $4; exit}')
  echo "el motor atiende en $puerto"
}
entra() { curl -sS -m 4 "http://192.168.1.5:$puerto/zc?action=getInfo" 2> /dev/null | grep -q '"remoteName"'; }
# Es la que arma `orden_para`, con el puerto de este motor.
pegar() { dentro fish -c "$(sed "s/42665/$puerto/g" <<< "$orden")"; }
orden=$(grep -A 3 'orden_para(42_665, &raiz, || None).as_deref()' src/plataforma/linux/cortafuegos.rs | grep -o '"[^"]*"' | tr -d '"\n')
echo "la orden: $orden"

encender
comprobar "sin cortafuegos el celular entra" entra
dentro sh -c 'ufw default deny incoming; ufw default allow outgoing; ufw --force enable; systemctl enable ufw' 2>&1 | tail -2
comprobar "ufw no lo deja entrar" '! entra'
pegar
comprobar "pegada la orden, entra" entra
dentro iptables -S ufw-user-input
unidad=$(dentro systemctl list-timers --all --no-legend --no-pager | grep -o 'run-[^ ]*\.timer' | tail -1)
dentro systemctl start "${unidad%.timer}.service"; sleep 1
comprobar "a la hora se cierra ($unidad)" '! entra'
pegar
comprobar "se puede pegar otra vez" entra
docker restart pc > /dev/null; sleep 8
encender
dentro sh -c 'systemctl is-active ufw; ufw status | head -5'
reglas=$(dentro iptables -S ufw-user-input)
comprobar "después de apagar el equipo no quedó nada abierto ($reglas)" '[ "$reglas" = "-N ufw-user-input" ]'
comprobar "y el celular no entra" '! entra'
pegar
comprobar "y la orden nueva sirve para el puerto nuevo" entra
echo "--- registro del motor, con más detalle"
docker exec -u persona pc sh -c 'cat ~/motor.log' | grep -v -i "key\|token" | head -40
exit $fallas
