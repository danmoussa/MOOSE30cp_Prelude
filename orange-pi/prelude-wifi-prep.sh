#!/usr/bin/env bash
# Gets the Orange Pi's UWE5622 radio ready for Prelude's access point.
# Run by prelude-wifi-prep.service before preluded starts.
set -u
IFACE="${1:-wlan0}"

# Orange Pi OS loads sprdwl_ng from aw859a-wifi.service; wait for wlan0.
for _ in $(seq 1 60); do
    [ -e "/sys/class/net/${IFACE}" ] && break
    sleep 0.5
done
if [ ! -e "/sys/class/net/${IFACE}" ]; then
    echo "prelude-wifi-prep: ${IFACE} never appeared; is the Wi-Fi driver loaded?" >&2
    exit 1
fi

rfkill unblock wifi 2>/dev/null || true
nmcli device set "${IFACE}" managed no 2>/dev/null || true
# Power save delays the first WPA2 handshake by many seconds on this chip.
iw dev "${IFACE}" set power_save off 2>/dev/null || true
iw reg set US 2>/dev/null || true
exit 0
