# Hardware: Prelude on a Zero-size board (BMW E30 build)

This branch runs CarPlay on a small single-board computer instead of the
Spotify Car Thing. Everything fits a 1.75" × 3.5" enclosure, plus one gauge
screen mounted somewhere else in the car.

* **CarPlay screen:** 2" capacitive touch LCD, landscape, in the enclosure.
* **Gauge screen:** 1.47" LCD, widescreen landscape, mounted elsewhere. It
  shows the next turn, the song and the time.
* **Controls:** one rotary knob that pushes to select, and one Back button.
* **Sound:** CarPlay audio goes to the stock radio's AUX input. A USB mic
  handles Siri and calls.

There are two supported boards. **The Orange Pi Zero 2W is the recommended
one**: its built-in Wi-Fi does 5 GHz, which wireless CarPlay needs, and it has
a headphone jack. The Raspberry Pi Zero 2 W needs extra USB parts for both.

---

## 1. Parts list

### Orange Pi Zero 2W build (recommended)

| # | Part | Notes |
|---|---|---|
| 1 | Orange Pi Zero 2W, 2 GB or 4 GB | Comes with a Wi-Fi antenna; attach it |
| 2 | Orange Pi Zero 2W expansion board | Adds 2 USB ports, Ethernet and a headphone jack |
| 3 | 2×20 male pin header | The board ships without one; solder it on |
| 4 | microSD card, 16 GB or larger, A1/A2 rated | For Orange Pi OS Debian 12 |
| 5 | Waveshare 2inch Capacitive Touch LCD | ST7789 screen, CST816D touch, 240×320 |
| 6 | Waveshare 1.47inch LCD Module (non-touch) | ST7789V3, 172×320, rounded corners |
| 7 | USB microphone (small plug-in kind) | Siri and phone calls |
| 8 | 3.5 mm stereo cable | Expansion board headphone jack → radio AUX in |
| 9 | EC11 rotary encoder with push switch | Knob; push = Select |
| 10 | Momentary push button | Back |
| 11 | 12 V → 5 V, 3 A buck converter with USB-C lead | Wire to an ignition-switched 12 V feed |
| 12 | Female-to-female jumper wires or ribbon cable | Screens and controls to the header |
| 13 | Small heatsink for the H618 chip | Recommended; the enclosure is sealed |
| 14 | USB-A to Lightning or USB-C cable | Only for wired CarPlay, or first pairing |

### Raspberry Pi Zero 2 W build

| # | Part | Notes |
|---|---|---|
| 1 | Raspberry Pi Zero 2 W with pin header | |
| 2 | microSD card, 16 GB or larger | |
| 3 | Waveshare 2inch Capacitive Touch LCD | Same as above |
| 4 | Waveshare 1.47inch LCD Module (non-touch) | Same as above |
| 5 | USB OTG adapter and a small powered USB hub | The Pi has only one data USB port |
| 6 | USB sound card with headphone out and mic in | The Pi has no headphone jack |
| 7 | USB Wi-Fi adapter with 5 GHz AP mode (MT7612U) | The Pi's own Wi-Fi is 2.4 GHz only, so without this CarPlay must be wired |
| 8 | 3.5 mm stereo cable | Sound card → radio AUX in |
| 9 | EC11 rotary encoder with push switch | |
| 10 | Momentary push button | |
| 11 | 12 V → 5 V, 3 A buck converter, micro-USB lead | Ignition-switched |
| 12 | Jumper wires | |

---

## 2. How everything connects

```
 iPhone ─── Wi-Fi 5 GHz + Bluetooth ────►┌──────────────────────────────┐
 iPhone ─── USB cable (optional) ───────►│ USB port 1                   │
 USB microphone ────────────────────────►│ USB port 2                   │
 Radio AUX in ◄──── 3.5 mm cable ────────│ Headphone jack               │
 12 V key-on ─► 12V→5V 3A converter ────►│ USB-C power                  │
                                         │                              │
                                         │      Orange Pi Zero 2W       │
                                         │   on its expansion board     │
                                         │                              │
                                         │        40-pin header         │
                                         └───┬───────────┬──────────┬───┘
                                             │           │          │
                        SPI1 CS0 + I2C touch │  SPI1 CS1 │          │ GPIO
                                             ▼           ▼          ▼
                              ┌──────────────────┐ ┌──────────────┐ ┌──────────────┐
                              │ 2" touch LCD     │ │ 1.47" gauge  │ │ Knob: turn,  │
                              │ CarPlay,         │ │ widescreen,  │ │ push=Select  │
                              │ landscape,       │ │ mounted      │ │ Back button  │
                              │ in the enclosure │ │ elsewhere    │ │              │
                              └──────────────────┘ └──────────────┘ └──────────────┘
                                 (both screens share the SPI clock and data wires)
```

On the Raspberry Pi build, the USB hub sits on the Pi's data port and carries
the USB sound card (to the radio AUX, and the mic), the 5 GHz USB Wi-Fi
adapter, and the optional iPhone cable. The gauge gets its own SPI bus (SPI1),
so it doesn't share wires with the CarPlay screen.

---

## 3. Orange Pi Zero 2W wiring

Header pins are the physical pin numbers on the 40-pin header (pin 1 is the
square pad, next to the board corner).

### Every header pin used

| Pin | Signal | Goes to | | Pin | Signal | Goes to |
|---|---|---|---|---|---|---|
| 1 | 3.3 V | 2" VCC | | 2 | — | |
| 3 | PI8 I2C1 SDA | 2" TP_SDA | | 4 | — | |
| 5 | PI7 I2C1 SCL | 2" TP_SCL | | 6 | GND | 2" GND |
| 7 | — | | | 8 | — | |
| 9 | GND | Gauge GND | | 10 | — | |
| 11 | — | | | 12 | PI1 | 2" LCD_RST |
| 13 | — | | | 14 | — | |
| 15 | — | | | 16 | PI14 | Back button |
| 17 | 3.3 V | Gauge VCC | | 18 | PH4 | 2" LCD_DC |
| 19 | PH7 SPI1 MOSI | 2" MOSI **and** gauge DIN | | 20 | — | |
| 21 | — | | | 22 | — | |
| 23 | PH6 SPI1 CLK | 2" SCLK **and** gauge CLK | | 24 | PH5 SPI1 CS0 | 2" LCD_CS |
| 25 | — | | | 26 | PH9 SPI1 CS1 | Gauge CS |
| 27 | — | | | 28 | — | |
| 29 | PI0 | 2" TP_RST | | 30 | — | |
| 31 | PI15 | 2" TP_INT (optional) | | 32 | PI11 | 2" LCD_BL |
| 33 | PI12 | Knob push (Select) | | 34 | — | |
| 35 | PI2 | Knob A | | 36 | PC12 | Gauge DC |
| 37 | PI16 | Knob B | | 38 | PI4 | Gauge RST |
| 39 | GND | Knob common, Back button | | 40 | PI3 | Gauge BL |

### 2" touch screen (15-pin connector)

| Screen pin | Header pin |
|---|---|
| VCC | 1 |
| GND | 6 |
| MOSI | 19 |
| SCLK | 23 |
| LCD_CS | 24 |
| LCD_DC | 18 |
| LCD_RST | 12 |
| LCD_BL | 32 |
| TP_SDA | 3 |
| TP_SCL | 5 |
| TP_RST | 29 |
| TP_INT | 31 (optional) |
| MISO, SD_CS, second 3V3 | leave unconnected |

### 1.47" gauge screen (8-pin connector)

| Screen pin | Header pin |
|---|---|
| VCC | 17 |
| GND | 9 |
| DIN | 19 (spliced with the 2" MOSI) |
| CLK | 23 (spliced with the 2" SCLK) |
| CS | 26 |
| DC | 36 |
| RST | 38 |
| BL | 40 |

The Orange Pi has only one SPI bus on its header, so pins 19 and 23 each feed
both screens. Splice them with a short Y close to the board. Keep the gauge
cable under about 30 cm, and twist its CLK and DIN wires each with a ground
wire. If the CarPlay picture shows speckles, set `PRELUDE_SPI_SPEED_HZ=24000000`
in `/etc/prelude/preluded.env`.

### Knob and Back button

| Part | Leg | Header pin |
|---|---|---|
| Encoder | A | 35 |
| Encoder | B | 37 |
| Encoder | C (common) | 39 |
| Encoder switch | one leg | 33 |
| Encoder switch | other leg | 39 |
| Back button | one leg | 16 |
| Back button | other leg | 39 |

No resistors are needed; the board's internal pull-ups are used.

### Expansion board, power and audio

| From | To |
|---|---|
| Expansion board headphone jack | 3.5 mm cable → radio AUX input |
| Expansion board USB port 1 | USB microphone |
| Expansion board USB port 2 | iPhone cable (wired CarPlay, optional) |
| Expansion board Ethernet | Home router, only for setup and SSH |
| Orange Pi USB-C power port | 12 V→5 V converter output |
| Converter input + | Ignition-switched 12 V |
| Converter input − | Chassis ground |

---

## 4. Raspberry Pi Zero 2 W wiring

### 2" touch screen

| Screen pin | Pi GPIO | Header pin |
|---|---|---|
| VCC | 3.3 V | 1 |
| GND | GND | 6 |
| MOSI | GPIO10 (SPI0 MOSI) | 19 |
| SCLK | GPIO11 (SPI0 SCLK) | 23 |
| LCD_CS | GPIO8 (SPI0 CE0) | 24 |
| LCD_DC | GPIO25 | 22 |
| LCD_RST | GPIO27 | 13 |
| LCD_BL | GPIO13 | 33 |
| TP_SDA | GPIO2 (I2C1 SDA) | 3 |
| TP_SCL | GPIO3 (I2C1 SCL) | 5 |
| TP_RST | GPIO17 | 11 |
| TP_INT | GPIO4 | 7 (optional) |
| MISO, SD_CS, second 3V3 | leave unconnected | |

### 1.47" gauge screen (its own bus, SPI1)

| Screen pin | Pi GPIO | Header pin |
|---|---|---|
| VCC | 3.3 V | 17 |
| GND | GND | 9 |
| DIN | GPIO20 (SPI1 MOSI) | 38 |
| CLK | GPIO21 (SPI1 SCLK) | 40 |
| CS | GPIO18 (SPI1 CE0) | 12 |
| DC | GPIO24 | 18 |
| RST | GPIO23 | 16 |
| BL | GPIO12 | 32 |

### Knob and Back button

| Part | Leg | Pi GPIO | Header pin |
|---|---|---|---|
| Encoder | A | GPIO5 | 29 |
| Encoder | B | GPIO6 | 31 |
| Encoder switch | one leg | GPIO26 | 37 |
| Back button | one leg | GPIO22 | 15 |
| Encoder common, switch and button other legs | GND | | 39 |

### USB, power and audio

| From | To |
|---|---|
| Pi USB data port (the inner one) | OTG adapter → powered USB hub |
| Hub | USB sound card (headphone out → radio AUX, mic in) |
| Hub | MT7612U USB Wi-Fi adapter (wireless CarPlay) |
| Hub | iPhone cable (wired CarPlay, optional) |
| Pi USB power port (the outer one) | 12 V→5 V converter output |

---

## 5. In the car

* **Power:** take 12 V from a feed that's only live with the key on, so the
  board doesn't drain the battery. A 3 A converter covers the board, both
  screens and USB devices.
* **Power cuts:** the E30's voltage dips when cranking. That can reboot the
  board, which is fine, but cutting power mid-write can damage the SD card.
  A power-off delay module, or a read-only root filesystem, removes the risk.
* **Heat:** the enclosure is small and sealed, and summer dash temperatures are
  high. Put a heatsink on the main chip and leave a vent if you can.
* **Radio:** set the radio to AUX. CarPlay volume follows the iPhone's volume;
  set the radio's AUX level once.
* **Wi-Fi antenna (Orange Pi):** keep it attached and away from metal so the
  iPhone gets a strong 5 GHz signal.

Setup and install steps for each board are in
[orange-pi/README.md](orange-pi/README.md) and
[raspberry-pi/README.md](raspberry-pi/README.md).
