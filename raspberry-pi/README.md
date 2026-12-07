# Prelude on a Raspberry Pi Zero 2 W (Concept B)

* **CarPlay screen:** Waveshare 2inch Capacitive Touch LCD (ST7789 + CST816D),
  landscape, 320×240, on SPI0. Touch works through a small bridge service.
* **Gauge screen:** Waveshare 1.47inch LCD (ST7789V3), widescreen landscape,
  320×172, on SPI1, mounted elsewhere in the car.

This branch adds a `raspberry-pi` build of `preluded`. It runs the same CarPlay /
Android Auto stack as the Car Thing image, with these changes:

| Car Thing | Raspberry Pi build |
|---|---|
| Weston compositor + 800×480 panel | `SpiSplitPresenter` scales the 800×480 projection frame onto the SPI screen (letterboxed to 320×192 by default) |
| Amlogic decoder `/dev/video1` | VideoCore decoder `/dev/video10` (`bcm2835-codec-decode`) |
| Built-in touchscreen | CST816D bridge creates `prelude-touch`, mapped to the coordinates Prelude expects |
| Car Thing knob + 7 buttons | Knob, knob push (Select) and Back from the `prelude-pi-input` overlay |

CarPlay still negotiates 800×480, so nothing in the CarPlay protocol changes.
Every frame (CarPlay, Android Auto, the settings menu, the status screens) is
scaled on the way to the screen.

## Code changes

| File | Change |
|---|---|
| `crates/carplay-media/src/spi_presenter.rs` | New. ST7789 driver for 1–4 SPI panels, NV12 → RGB565 scaling (fit or fill) |
| `crates/carplay-media/src/lib.rs` | `FramePresenter` = SPI presenter under `raspberry-pi`, Wayland otherwise |
| `crates/carplay-media/src/display_runtime.rs`, `linux_backend.rs` | Use `FramePresenter`; Pi mic opened through `plughw:` |
| `crates/carplay-media/src/backend_plan.rs`, `device_discovery.rs` | Pi decoder device and driver name |
| `crates/platform-superbird/src/linux_input.rs` | Touch is optional (`PRELUDE_INPUT_TOUCH`); Pi input device names |
| `crates/platform-superbird/src/input.rs` | Pi build only requires Select and Back keys |
| `crates/*/Cargo.toml` | `raspberry-pi` feature on `preluded`, `prelude-media`, `platform-superbird` |

The Car Thing build is unchanged when the feature is off.

| Pi service | Runs |
|---|---|
| `preluded` | CarPlay / Android Auto on the 2" screen |
| `prelude-touch` | `cst816_touch_bridge.py`: CST816D → virtual touchscreen |
| `prelude-gauge` | `gauge_1in47.py`: the 1.47" landscape gauge |

## Parts

* Raspberry Pi Zero 2 W, microSD card
* Waveshare 2inch Capacitive Touch LCD
* Waveshare 1.47inch LCD Module (non-touch)
* USB OTG adapter + small powered USB hub
* USB sound card with headphone out and mic in (CarPlay audio, Siri, calls)
* USB Wi-Fi adapter with 5 GHz access-point mode (wireless CarPlay)
* EC11 rotary encoder with push switch, one push button for Back
* 12 V → 5 V 3 A converter, ignition-switched

## Wiring

**2" touch screen (SPI0 + I2C1)**, 15-pin header:

| Screen pin | Pi | Pin |
|---|---|---|
| VCC | 3.3 V | 1 |
| GND | GND | 6 |
| MOSI | GPIO10 | 19 |
| SCLK | GPIO11 | 23 |
| LCD_CS | GPIO8 | 24 |
| LCD_DC | GPIO25 | 22 |
| LCD_RST | GPIO27 | 13 |
| LCD_BL | GPIO13 | 33 |
| TP_SDA | GPIO2 | 3 |
| TP_SCL | GPIO3 | 5 |
| TP_RST | GPIO17 | 11 |
| TP_INT | GPIO4 | 7 (optional; the bridge polls) |
| MISO, SD_CS, 3V3 | not connected | |

**1.47" gauge screen (SPI1)**:

| Screen pin | Pi | Pin |
|---|---|---|
| VCC | 3.3 V | 17 |
| GND | GND | 9 |
| DIN | GPIO20 | 38 |
| CLK | GPIO21 | 40 |
| CS | GPIO18 | 12 |
| DC | GPIO24 | 18 |
| RST | GPIO23 | 16 |
| BL | GPIO12 | 32 |

The gauge runs at 16 MHz so it tolerates a longer cable to wherever it's
mounted. Keep that run under about 30 cm, twist each signal with a ground,
or drop `GAUGE_SPI_SPEED_HZ` to `8000000`. It only redraws once a second,
so speed doesn't matter.

**Controls**:

| Control | GPIO | Pin |
|---|---|---|
| Encoder A / B | GPIO5 / GPIO6 | 29 / 31 |
| Encoder push (Select) | GPIO26 | 37 |
| Back button | GPIO22 | 15 |
| Encoder common, button other leg | GND | 39 |

## Build (on the Mac, with Docker Desktop)

Apple Silicon builds arm64 Linux natively, so this takes minutes, not hours.

From the root of this repository:

```bash
./raspberry-pi/build-on-mac.sh
```

The binary lands in `raspberry-pi/out/preluded`. The first build also adds
`gpiocdev` and `spidev` to `Cargo.lock`.

## Install on the Pi

1. In Raspberry Pi Imager, flash **Raspberry Pi OS Lite (64-bit)**. In the
   settings, set hostname `prelude-pi`, username `pi`, enable SSH, and add your
   home Wi-Fi so you can reach it for setup.
2. From the Mac:

```bash
scp -r raspberry-pi pi@prelude-pi.local:~/prelude-pi
ssh pi@prelude-pi.local "cd ~/prelude-pi && sudo ./install-on-pi.sh && sudo reboot"
```

3. After the reboot the 2" screen shows Prelude's waiting screen and the
   1.47" screen shows the clock. Pair the iPhone over Bluetooth (look for
   **Prelude** in Settings → General → CarPlay) or plug it into the hub.

Logs:

```bash
ssh pi@prelude-pi.local "journalctl -u preluded -u prelude-touch -u prelude-gauge -f"
```

## First-light checks

**2" CarPlay screen** (`/etc/default/preluded`, then `sudo systemctl restart preluded`):

* Dark: `ls /dev/spidev*` must list `spidev0.0` and `spidev1.0`.
* Upside down: `PRELUDE_SPI_MADCTL=0xA0`.
* Picture mirrored: try `0x20` or `0xE0`.
* Colors inverted: `PRELUDE_SPI_INVERT=0`.
* Bars too thick: `PRELUDE_SPI_SCALE=fill` (crops CarPlay's sides instead).

**Touch** (`/etc/default/prelude-touch`):

```bash
ssh pi@prelude-pi.local "sudo systemctl stop preluded prelude-touch && sudo /usr/local/bin/cst816_touch_bridge.py --calibrate"
```

Tap the four corners. Top-left should print `screen=(0, 0)` and bottom-right
`screen=(319, 239)`. If not, flip `TOUCH_SWAP_XY`, `TOUCH_INVERT_X` or
`TOUCH_INVERT_Y`, then `sudo systemctl start prelude-touch preluded`. If no
lines print at all, `i2cdetect -y 1` should show `15`.

**1.47" gauge** (`/etc/default/prelude-gauge`, then `sudo systemctl restart prelude-gauge`):

* Shifted or a noise strip: `GAUGE_Y_OFFSET` (try `0`, or `GAUGE_X_OFFSET=34`).
* Upside down: `GAUGE_MADCTL=0xA0`.

**Knob:** `cat /proc/bus/input/devices` must list `prelude-keys`,
`prelude-rotary` and `prelude-touch`. Too fast or slow: change
`rotary-encoder,steps-per-period` (`4`, `2` or `1`) in the overlay and reinstall.

**Decoder:** `cat /sys/class/video4linux/video10/name` must print
`bcm2835-codec-decode`.

## What the gauge shows

Right now: the clock. The next-turn and now-playing rows read
`/run/prelude/gauge.json` and show a dash until something writes it.
Prelude doesn't extract route guidance or now-playing data from the phone yet;
that's the next piece of daemon work, and it writes this file:

```json
{"turn": "right", "distance": "0.3 mi", "street": "Main St",
 "title": "Song title", "artist": "Artist"}
```

To test the layout before then:

```bash
ssh pi@prelude-pi.local "echo '{\"turn\":\"right\",\"distance\":\"0.3 mi\",\"street\":\"Main St\",\"title\":\"Song title\",\"artist\":\"Artist\"}' | sudo tee /run/prelude/gauge.json"
```

## Not yet tested on hardware

This port has not been built or run on a Pi yet. Expect to adjust:

* screen rotation (`MADCTL`) and the gauge offset (see above);
* touch axes (calibration above);
* memory: 512 MB is tight with wireless CarPlay. Keep the OS Lite and add
  swap if the daemon is killed;
* the microphone: Prelude expects a 48 kHz stereo input; the Pi build opens it
  through ALSA's `plughw:` layer so mono USB mics are converted.
