#!/bin/bash
export PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME=/root WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 LIBGL_ALWAYS_SOFTWARE=1 GTK_A11Y=none LANG=C.UTF-8
mount -t proc p /proc; mount -t sysfs s /sys; mountpoint -q /dev || mount -t devtmpfs d /dev; mkdir -p /dev/pts /dev/shm; mount -t devpts d /dev/pts; mount -t tmpfs t /dev/shm; mount -t tmpfs t /tmp; mount -t tmpfs t /run; chmod 1777 /tmp /dev/shm
ip link set lo up; i=$(ls /sys/class/net | grep -v lo | head -1); ip addr add 10.0.2.15/24 dev $i; ip link set $i up; ip route add default via 10.0.2.2; echo nameserver 10.0.2.3 > /etc/resolv.conf
mkdir -p /tmp/.X11-unix; dbus-uuidgen > /etc/machine-id
{
echo "kernel $(uname -r), pages of $(getconf PAGESIZE) bytes"
part=$(sed "s/.*part=//;s/ .*//" /proc/cmdline)
[ $part != units ] || for t in /v/tests/*; do echo "== $t"; timeout 600 $t 2>&1 | grep -E "test result|FAILED|panicked"; done
export VOLANT_SMOKE_DIR=/out VOLANT_TEST_PACE=8
if [ $part = canard ]; then VOLANT_DATA_DIR=/tmp/c timeout 1700 xvfb-run -a -s "-screen 0 1360x900x24" dbus-run-session -- sh -c 'echo | gnome-keyring-daemon --unlock --components=secrets; /v/volant --canard-selftest' > /out/canard-log.txt 2>&1; echo "exit $?"; cat /out/canard.txt; fi
if [ $part = smoke ]; then VOLANT_DATA_DIR=/tmp/a timeout 1700 xvfb-run -a -s "-screen 0 1360x900x24" dbus-run-session -- /v/volant --smoke-test > /out/log.txt 2>&1; echo "exit $?"; cat /out/report.txt; fi
echo "== done"
} 2>&1 | tee /out/all.txt
sync; mount -o remount,ro /; echo o > /proc/sysrq-trigger; sleep 20
