#!/usr/bin/env bash
# Proves the Orange Pi's built-in Wi-Fi can run the 5 GHz access point that
# wireless CarPlay needs, without Prelude. Run on the Orange Pi:
#   sudo ./wifi-ap-test.sh
# Then look on the iPhone (Settings > Wi-Fi) for "prelude-test" and join it
# with the password prelude-test-5g. The test stops after 3 minutes or Ctrl-C.
set -u
IFACE=wlan0
CHANNEL="${1:-36}"
CONF=/tmp/prelude-ap-test.conf

echo "== hostapd version (2.10 beacons on 5 GHz with this chip; 2.11 needs the driver fix)"
hostapd -v 2>&1 | head -1
echo "== Wi-Fi driver"
basename "$(readlink -f /sys/class/net/${IFACE}/device/driver 2>/dev/null)" 2>/dev/null || echo "no ${IFACE}"
echo "== AP mode supported?"
iw list 2>/dev/null | sed -n '/Supported interface modes/,/^\s*Band\|software/p' | grep -E '\* (AP|managed)' || echo "iw list shows no AP mode"
echo "== 5 GHz channel ${CHANNEL} allowed?"
iw list 2>/dev/null | grep -E "\[${CHANNEL}\]" || echo "channel ${CHANNEL} not listed"

systemctl stop preluded 2>/dev/null || true
nmcli device set "${IFACE}" managed no 2>/dev/null || true
rfkill unblock wifi 2>/dev/null || true
iw dev "${IFACE}" set power_save off 2>/dev/null || true
ip link set "${IFACE}" down
ip addr flush dev "${IFACE}"
ip link set "${IFACE}" up
ip addr add 10.47.0.1/24 dev "${IFACE}"

HW_MODE=a
[ "${CHANNEL}" -le 14 ] && HW_MODE=g
cat > "${CONF}" <<CONFIG
interface=${IFACE}
driver=nl80211
ssid=prelude-test
country_code=US
hw_mode=${HW_MODE}
channel=${CHANNEL}
ieee80211n=1
wmm_enabled=1
ht_capab=[SHORT-GI-20]
auth_algs=1
wpa=2
wpa_key_mgmt=WPA-PSK
rsn_pairwise=CCMP
wpa_passphrase=prelude-test-5g
CONFIG

echo "== Starting hostapd on channel ${CHANNEL}. Look for 'prelude-test' on the iPhone."
timeout 180 hostapd "${CONF}"
STATUS=$?
ip addr flush dev "${IFACE}"
echo
echo "hostapd exited (${STATUS}). If the iPhone saw and joined prelude-test, the hardware works."
echo "Restart Prelude with: sudo systemctl start preluded"
