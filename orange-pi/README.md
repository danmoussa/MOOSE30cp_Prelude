# Prelude on an Orange Pi Zero 2W

This fork runs Prelude's CarPlay / Android Auto stack on an **Orange Pi Zero 2W**
(Allwinner H618) instead of a Spotify Car Thing:

* **CarPlay screen:** Waveshare 2inch Capacitive Touch LCD (ST7789 + CST816D),
  landscape 320×240. Touch works through a small bridge service.
* **Gauge screen:** Waveshare 1.47inch LCD (ST7789V3), widescreen landscape
  320×172, mounted elsewhere in the car.
* **Audio:** CarPlay sound out of the expansion board's headphone jack to the
  car radio's AUX input; a USB microphone for Siri and calls.
* **Phone:** wireless CarPlay over the board's built-in dual-band Wi-Fi and
  Bluetooth, or wired through the expansion board's USB port.

Build with `--features orange-pi`. The Car Thing build is unchanged without it.

## How it differs from the Car Thing build

| Car Thing | `orange-pi` build |
|---|---|
| Weston + 800×480 panel | `SpiSplitPresenter` scales the 800×480 frame onto the 2" SPI screen (letterboxed to 320×192) |
| Amlogic hardware H.264 decoder | CPU decoding with GStreamer `avdec_h264` (gst-libav) on the H618's four cores; H.265 is turned off |
| USB DAC output | ALSA card named in `PRELUDE_AUDIO_CARD` (`audiocodec`, the expansion board's headphone jack) |
| Built-in microphone | USB microphone, renamed `Superbird` by `prelude-audio.conf`, opened through `plughw:` |
| Built-in touchscreen | CST816D bridge creates `prelude-touch` |
| Knob + 7 buttons | Knob, knob push (Select) and Back from the `prelude-input` overlay |
| Device-tree accessory identity | `[iap2]` identity in `config.toml` |

The code is organized as building-block features in `prelude-media`
(`spi-display`, `software-h264`, `named-audio-card`, `usb-microphone`,
`pi-codec`) and `knob-input` in `platform-superbird`. `orange-pi` and
`raspberry-pi` in `preluded` each turn on the blocks their board needs.

## Parts

* Orange Pi Zero 2W, 2 GB or 4 GB, with its Wi-Fi antenna
* Orange Pi Zero 2W expansion board (USB ×2, headphone jack)
* microSD card, 16 GB+
* Waveshare 2inch Capacitive Touch LCD
* Waveshare 1.47inch LCD Module (non-touch)
* USB microphone
* 3.5 mm audio cable to the radio's AUX input
* EC11 rotary encoder with push switch, one push button for Back
* 12 V → 5 V 3 A converter, ignition-switched, with a USB-C lead
* 2×20 pin header (the board ships without one) and jumper wires

## Wiring

GPIO numbers in the `.env` files are Allwinner line offsets:
bank × 32 + pin (PH4 = 7 × 32 + 4 = 228).

**2" touch screen** (SPI1 CS0 + I2C1), 15-pin header:

| Screen pin | Orange Pi | Header pin |
|---|---|---|
| VCC | 3.3 V | 1 |
| GND | GND | 6 |
| MOSI | PH7 (SPI1_MOSI) | 19 |
| SCLK | PH6 (SPI1_CLK) | 23 |
| LCD_CS | PH5 (SPI1_CS0) | 24 |
| LCD_DC | PH4 | 18 |
| LCD_RST | PI1 | 12 |
| LCD_BL | PI11 | 32 |
| TP_SDA | PI8 (I2C1_SDA) | 3 |
| TP_SCL | PI7 (I2C1_SCL) | 5 |
| TP_RST | PI0 | 29 |
| TP_INT | PI15 | 31 (optional; the bridge polls) |
| MISO, SD_CS, 3V3 | not connected | |

**1.47" gauge** (SPI1 CS1). The Zero 2W has one SPI bus on its header, so
the gauge shares the 2" screen's clock and data wires:

| Screen pin | Orange Pi | Header pin |
|---|---|---|
| VCC | 3.3 V | 17 |
| GND | GND | 9 |
| DIN | PH7 (shared with the 2" MOSI) | 19 |
| CLK | PH6 (shared with the 2" SCLK) | 23 |
| CS | PH9 (SPI1_CS1) | 26 |
| DC | PC12 | 36 |
| RST | PI4 | 38 |
| BL | PI3 | 40 |

Because the gauge's cable hangs off the same clock wire as the CarPlay
screen, keep it short (under about 30 cm), twist each signal with a ground,
or put the 2" screen right next to the board. If the CarPlay picture shows
speckles, lower `PRELUDE_SPI_SPEED_HZ` to `24000000`.

**Controls:**

| Control | Orange Pi | Header pin |
|---|---|---|
| Encoder A / B | PI2 / PI16 | 35 / 37 |
| Encoder push (Select) | PI12 | 33 |
| Back button | PI14 | 16 |
| Encoder common, button other leg | GND | 39 |

**Expansion board:** headphone jack → radio AUX; USB mic in one USB port;
optional iPhone cable in the other. Power the Orange Pi from the 5 V converter
through its USB-C power port.

## Build (on the Mac, with Docker Desktop)

```bash
cd ~/prelude-orangepi
./orange-pi/build-on-mac.sh
```

The binary lands in `orange-pi/out/preluded`.

## Install on the Orange Pi

1. Flash the official **Orange Pi OS Debian 12 (Bookworm) server image** for
   the Zero 2W. Plug the expansion board's **Ethernet** port into your router:
   once Prelude is installed, the board's Wi-Fi becomes the CarPlay access
   point and leaves your home network, so Ethernet is how you reach it. On
   first boot, log in as `orangepi`, run `sudo orangepi-config` to enable SSH,
   and set the hostname to `prelude-opi`.
2. From the Mac:

```bash
cd ~/prelude-orangepi
scp -r orange-pi orangepi@prelude-opi.local:~/prelude-opi
ssh orangepi@prelude-opi.local "cd ~/prelude-opi && sudo ./install-on-orangepi.sh && sudo reboot"
```

3. After the reboot the 2" screen shows Prelude's waiting screen and the
   1.47" screen shows the clock. Pair the iPhone over Bluetooth (look for
   **Prelude** in Settings → General → CarPlay) or plug it into the expansion
   board's USB port.

Logs:

```bash
ssh orangepi@prelude-opi.local "journalctl -u preluded -u prelude-touch -u prelude-gauge -f"
```

## First-light checks

```bash
ssh orangepi@prelude-opi.local "ls /dev/spidev1.*; gpiodetect; aplay -l; cat /proc/bus/input/devices | grep -A1 prelude"
```

* `/dev/spidev1.0` and `/dev/spidev1.1` must exist. If not, check that
  `/boot/orangepiEnv.txt` has `spi1-cs0-cs1-spidev` on its `overlays=` line.
* `aplay -l` must list a card called `audiocodec`. If the headphone jack's
  card has another id, put that id in `PRELUDE_AUDIO_CARD` in
  `/etc/default/preluded`. If it plays silently, open `alsamixer -c audiocodec`
  and raise the line-out level.
* The input list must show `prelude-keys`, `prelude-rotary` and
  `prelude-touch`.

**2" screen** (`/etc/default/preluded`, then `sudo systemctl restart preluded`):
upside down → `PRELUDE_SPI_MADCTL=0xA0`; mirrored → `0x20` or `0xE0`;
inverted colors → `PRELUDE_SPI_INVERT=0`; bars too thick → `PRELUDE_SPI_SCALE=fill`.

**Touch** (`/etc/default/prelude-touch`):

```bash
ssh orangepi@prelude-opi.local "sudo systemctl stop preluded prelude-touch && sudo /usr/local/bin/cst816_touch_bridge.py --calibrate"
```

Tap the four corners. Top-left should print `screen=(0, 0)` and bottom-right
`screen=(319, 239)`; flip `TOUCH_SWAP_XY`, `TOUCH_INVERT_X` or
`TOUCH_INVERT_Y` until they do, then `sudo systemctl start prelude-touch preluded`.

**1.47" gauge** (`/etc/default/prelude-gauge`): shifted or noise strip →
`GAUGE_Y_OFFSET` (try `0`, or `GAUGE_X_OFFSET=34`); upside down → `GAUGE_MADCTL=0xA0`.

## What the gauge shows

The clock now. Next-turn and now-playing rows read `/run/prelude/gauge.json`
and show a dash until something writes it; Prelude doesn't extract route
guidance or now-playing data from the phone yet. To test the layout:

```bash
ssh orangepi@prelude-opi.local "echo '{\"turn\":\"right\",\"distance\":\"0.3 mi\",\"street\":\"Main St\",\"title\":\"Song title\",\"artist\":\"Artist\"}' | sudo tee /run/prelude/gauge.json"
```

## Wi-Fi (wireless CarPlay)

Wireless CarPlay needs the board to run a 5 GHz access point. The Zero 2W's
Unisoc UWE5622 radio can, with these conditions, all handled by the installer:

| Problem on this chip | What the installer does |
|---|---|
| hostapd 2.11 reports the AP as up but sends no 5 GHz beacons | Debian 12's hostapd 2.10 works; the installer holds it at that version and warns otherwise |
| Power save makes an iPhone's first join take 12–25 s | `sprdwl_ng.conf` (`disable_powersave=1`) and `iw ... power_save off` at boot |
| NetworkManager fights hostapd for `wlan0` | `99-prelude-wifi.conf` marks `wlan0` unmanaged |
| Wide channels are less reliable | `config.toml` uses channel 36 at 20 MHz |

**Test the radio before anything else** (over Ethernet, before or after
installing Prelude):

```bash
ssh orangepi@prelude-opi.local "cd ~/prelude-opi && sudo ./wifi-ap-test.sh"
```

While it runs (3 minutes), open Settings → Wi-Fi on the iPhone, find
**prelude-test** and join with `prelude-test-5g`. If the phone sees and joins
it, the hardware is good for wireless CarPlay. The script also prints the
hostapd version, the driver name, and whether AP mode and channel 36 are
supported.

**If the phone never sees `prelude-test`:**

1. Try channel 149: `sudo ./wifi-ap-test.sh 149`. If that works, set
   `channel = 149` in `/etc/prelude/config.toml`.
2. If `hostapd -v` says 2.11 or later, install 2.10:
   

   ```bash
   sudo apt install --allow-downgrades "hostapd=$(apt-cache madison hostapd | awk '/2\.10/{print $3; exit}')" && sudo apt-mark hold hostapd
   ```
3. If it still fails, the fallback is a USB Wi-Fi adapter with 5 GHz AP mode
   (MT7612U chipset) in the expansion board's USB port, with
   `wifi_interface = "wlan1"` in `config.toml`. Wired CarPlay works either way.

**If it works but drops out after a while** (a known quirk of this driver),
reload the driver:

```bash
ssh orangepi@prelude-opi.local "sudo systemctl stop preluded && sudo modprobe -r sprdwl_ng && sudo modprobe sprdwl_ng && sudo systemctl start prelude-wifi-prep preluded"
```

**To put the board back on your home Wi-Fi** for updates:

```bash
ssh orangepi@prelude-opi.local "sudo systemctl stop preluded && sudo nmcli device set wlan0 managed yes"
```

## Known risks (not yet run on hardware)

* **CPU decoding:** 800×480 H.264 at 30 fps should fit on the H618's four
  cores, but watch `top` while CarPlay runs. If it can't keep up, set
  `display_max_fps = 24` in `config.toml`.
* **First compile:** this fork hasn't been compiled yet; send any build
  errors back for fixes.
