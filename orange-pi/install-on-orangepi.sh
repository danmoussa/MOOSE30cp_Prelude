#!/usr/bin/env bash
# Run on the Orange Pi from the copied orange-pi folder:
#   cd ~/prelude-opi && sudo ./install-on-orangepi.sh
set -euo pipefail
cd "$(dirname "$0")"
ENV_FILE=/boot/orangepiEnv.txt

apt-get update
apt-get install -y --no-install-recommends \
    device-tree-compiler gpiod i2c-tools bluez hostapd dnsmasq iw alsa-utils \
    gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
    gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-alsa \
    python3-evdev python3-smbus2 python3-libgpiod python3-spidev \
    python3-pil python3-numpy fonts-dejavu-core
# preluded starts hostapd and dnsmasq itself.
systemctl disable --now hostapd dnsmasq || true

# SPI1 with both chip selects (2" screen on CS0, 1.47" gauge on CS1) and
# I2C1 for touch.
add_overlay() {
    local key="$1" name="$2"
    if grep -q "^${key}=" "$ENV_FILE"; then
        grep -q "^${key}=.*\b${name}\b" "$ENV_FILE" || sed -i "s/^${key}=\(.*\)$/${key}=\1 ${name}/" "$ENV_FILE"
    else
        echo "${key}=${name}" >> "$ENV_FILE"
    fi
}
add_overlay overlays spi1-cs0-cs1-spidev
add_overlay overlays pi-i2c1

# Knob and Back button.
mkdir -p /boot/overlay-user
dtc -@ -I dts -O dtb -o /boot/overlay-user/prelude-input.dtbo prelude-input.dts
add_overlay user_overlays prelude-input

# The main pin controller's gpiochip (the one with ports PA..PI).
CHIP=$(gpiodetect | awk '/300b000\.pinctrl/ {print $1; exit}')
if [ -n "$CHIP" ]; then
    sed -i "s|/dev/gpiochip[0-9]*|/dev/${CHIP}|" preluded.env prelude-touch.env prelude-gauge.env
    echo "Using /dev/${CHIP} for the screen and touch GPIOs"
else
    echo "Could not find the 300b000.pinctrl gpiochip; check 'gpiodetect' and the *.env files"
fi

grep -qxF uinput /etc/modules || echo uinput >> /etc/modules

# Wi-Fi access point for wireless CarPlay on the built-in UWE5622 radio.
# hostapd 2.11 stops sending 5 GHz beacons on this chip unless the driver
# has Armbian's 2026 fix; Debian 12 ships 2.10, which works. Hold it there.
HOSTAPD_VERSION=$(hostapd -v 2>&1 | grep -o 'v2\.[0-9]*' | head -1)
echo "hostapd ${HOSTAPD_VERSION}"
case "$HOSTAPD_VERSION" in
    v2.10|v2.9) apt-mark hold hostapd ;;
    *) echo "WARNING: hostapd ${HOSTAPD_VERSION} may not beacon on 5 GHz with this Wi-Fi chip. Run ./wifi-ap-test.sh before driving." ;;
esac
mkdir -p /etc/NetworkManager/conf.d
install -m 0644 99-prelude-wifi.conf /etc/NetworkManager/conf.d/99-prelude-wifi.conf
install -m 0644 sprdwl_ng.conf /etc/modprobe.d/sprdwl_ng.conf
install -m 0755 prelude-wifi-prep.sh /usr/local/bin/prelude-wifi-prep.sh
install -m 0644 prelude-audio.conf /etc/modprobe.d/prelude-audio.conf
install -d /etc/prelude /var/lib/prelude
install -m 0644 config.toml /etc/prelude/config.toml
install -m 0644 preluded.env /etc/default/preluded
install -m 0644 prelude-touch.env /etc/default/prelude-touch
install -m 0644 prelude-gauge.env /etc/default/prelude-gauge
install -m 0755 out/preluded /usr/local/bin/preluded
install -m 0755 cst816_touch_bridge.py /usr/local/bin/cst816_touch_bridge.py
install -m 0755 gauge_1in47.py /usr/local/bin/gauge_1in47.py
install -m 0644 preluded.service prelude-touch.service prelude-gauge.service \
    prelude-wifi-prep.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable prelude-wifi-prep preluded prelude-touch prelude-gauge

echo
echo "Installed. After the reboot the board's Wi-Fi becomes Prelude's CarPlay"
echo "access point, so it leaves your home network: use the expansion board's"
echo "Ethernet port for SSH from then on (see README, Wi-Fi section)."
echo "Reboot now: sudo reboot"
