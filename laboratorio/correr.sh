#!/bin/bash
# Uso: correr.sh <carpeta con vmlinuz, raiz y disco.img> <número> <orden para lab…>
set -e
base=$1; n=$2; shift 2
t=$(mktemp -d)
cp -a "$base/raiz" "$t/raiz"
echo "LAB_VER=${LAB_VER:-} lab $*" | sed 's/^LAB_VER= //' > "$t/raiz/guion.sh"
(cd "$t/raiz" && find . | cpio -o -H newc --quiet | zstd -q -1 > "$t/initrd")
cp --sparse=always "$base/disco.img" "$t/disco.img"
timeout 170 qemu-system-x86_64 ${ACEL:--accel kvm -cpu host} -smp 2 -m 2048 -nographic -no-reboot \
  -kernel "$base/vmlinuz" -initrd "$t/initrd" -append "console=ttyS0 quiet panic=-1 rdinit=/init" \
  -drive file="$t/disco.img",if=virtio,format=raw,cache=unsafe -monitor none -serial stdio < /dev/null > "$base/salida-$n.txt" 2>&1 || true
rm -rf "$t"
