#!/usr/bin/env bash
# Run on the Pi from the copied raspberry-pi folder:
#   cd ~/prelude-pi && sudo ./install-on-pi.sh
set -euo pipefail
cd "$(dirname "$0")"
BOOT=/boot/firmware

apt-get update
apt-get install -y --no-install-recommends \
    device-tree-compiler bluez hostapd dnsmasq iw alsa-utils \
    gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
    gstreamer1.0-plugins-bad gstreamer1.0-alsa \
    python3-evdev python3-smbus2 python3-libgpiod python3-spidev \
    python3-pil python3-numpy fonts-dejavu-core
# preluded starts hostapd and dnsmasq itself.
systemctl disable --now hostapd dnsmasq || true

# SPI0 (2" CarPlay screen), SPI1 with one chip select (1.47" gauge),
# I2C1 (touch), the knob overlay and the H.264 decoder's memory.
dtc -@ -I dts -O dtb -o "$BOOT/overlays/prelude-pi-input.dtbo" prelude-pi-input.dts
for line in "dtparam=spi=on" "dtparam=i2c_arm=on" "dtoverlay=spi1-1cs" \
            "dtoverlay=prelude-pi-input" "gpu_mem=128"; do
    grep -qxF "$line" "$BOOT/config.txt" || echo "$line" >> "$BOOT/config.txt"
done
# Allow 64 KiB SPI transfers so a 320x240 frame goes out in 3 writes.
grep -q "spidev.bufsiz" "$BOOT/cmdline.txt" || sed -i '1 s/$/ spidev.bufsiz=65536/' "$BOOT/cmdline.txt"
# The touch bridge creates its device through uinput.
grep -qxF uinput /etc/modules || echo uinput >> /etc/modules

install -m 0644 prelude-audio.conf /etc/modprobe.d/prelude-audio.conf
install -d /etc/prelude /var/lib/prelude
install -m 0644 config.toml /etc/prelude/config.toml
install -m 0644 preluded.env /etc/default/preluded
install -m 0644 prelude-touch.env /etc/default/prelude-touch
install -m 0644 prelude-gauge.env /etc/default/prelude-gauge
install -m 0755 out/preluded /usr/local/bin/preluded
install -m 0755 cst816_touch_bridge.py /usr/local/bin/cst816_touch_bridge.py
install -m 0755 gauge_1in47.py /usr/local/bin/gauge_1in47.py
install -m 0644 preluded.service prelude-touch.service prelude-gauge.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable preluded prelude-touch prelude-gauge

echo "Installed. Reboot now: sudo reboot"
