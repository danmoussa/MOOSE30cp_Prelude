#!/usr/bin/env python3
"""The 1.47" gauge screen (Waveshare 1.47inch LCD, ST7789V3, 172x320) in
widescreen landscape, 320x172, on SPI1 chip select 1 (shared with the 2" screen).

Shows the clock now. Next-turn and now-playing fields are read from
/run/prelude/gauge.json when something writes it, for example:
  {"turn": "right", "distance": "0.3 mi", "street": "Main St",
   "title": "Song title", "artist": "Artist"}
Prelude does not write that file yet; until it does those rows show a dash.
Settings come from /etc/default/prelude-gauge.
"""

import json
import os
import time

import gpiod
import numpy
import spidev
from gpiod.line import Direction, Value
from PIL import Image, ImageDraw, ImageFont


def env_int(name, default):
    return int(os.environ.get(name, str(default)), 0)


SPI_BUS = env_int("GAUGE_SPI_BUS", 1)
SPI_DEVICE = env_int("GAUGE_SPI_DEVICE", 0)
SPI_SPEED_HZ = env_int("GAUGE_SPI_SPEED_HZ", 16_000_000)
GPIO_CHIP = os.environ.get("GAUGE_GPIOCHIP", "/dev/gpiochip0")
DC = env_int("GAUGE_DC_GPIO", 24)
RESET = env_int("GAUGE_RESET_GPIO", 23)
BACKLIGHT = env_int("GAUGE_BACKLIGHT_GPIO", 12)
WIDTH = env_int("GAUGE_WIDTH", 320)
HEIGHT = env_int("GAUGE_HEIGHT", 172)
X_OFFSET = env_int("GAUGE_X_OFFSET", 0)
Y_OFFSET = env_int("GAUGE_Y_OFFSET", 34)
MADCTL = env_int("GAUGE_MADCTL", 0x70)
INVERT = env_int("GAUGE_INVERT", 1)
DATA_FILE = os.environ.get("GAUGE_DATA_FILE", "/run/prelude/gauge.json")
CLOCK_24H = env_int("GAUGE_CLOCK_24H", 0)

FONT_BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
FONT_REGULAR = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"


class Panel:
    def __init__(self):
        self.gpio = gpiod.request_lines(
            GPIO_CHIP,
            consumer="prelude-gauge",
            config={
                (DC, RESET, BACKLIGHT): gpiod.LineSettings(
                    direction=Direction.OUTPUT, output_value=Value.INACTIVE
                )
            },
        )
        self.spi = spidev.SpiDev()
        self.spi.open(SPI_BUS, SPI_DEVICE)
        self.spi.max_speed_hz = SPI_SPEED_HZ
        self.spi.mode = 0
        time.sleep(0.02)
        self.gpio.set_value(RESET, Value.ACTIVE)
        time.sleep(0.12)
        self.command(0x01)  # software reset
        time.sleep(0.15)
        self.command(0x11)  # sleep out
        time.sleep(0.12)
        self.command(0x3A, [0x55])  # RGB565
        self.command(0x36, [MADCTL])  # landscape
        self.command(0x21 if INVERT else 0x20)
        self.command(0x13)
        self.command(0x29)  # display on
        self.gpio.set_value(BACKLIGHT, Value.ACTIVE)

    def command(self, command, parameters=()):
        self.gpio.set_value(DC, Value.INACTIVE)
        self.spi.writebytes([command])
        if parameters:
            self.gpio.set_value(DC, Value.ACTIVE)
            self.spi.writebytes(list(parameters))

    def show(self, image):
        x0, y0 = X_OFFSET, Y_OFFSET
        x1, y1 = x0 + WIDTH - 1, y0 + HEIGHT - 1
        self.command(0x2A, [x0 >> 8, x0 & 0xFF, x1 >> 8, x1 & 0xFF])
        self.command(0x2B, [y0 >> 8, y0 & 0xFF, y1 >> 8, y1 & 0xFF])
        self.command(0x2C)
        rgb = numpy.asarray(image.convert("RGB"), dtype=numpy.uint16)
        packed = ((rgb[..., 0] & 0xF8) << 8) | ((rgb[..., 1] & 0xFC) << 3) | (rgb[..., 2] >> 3)
        self.gpio.set_value(DC, Value.ACTIVE)
        self.spi.writebytes2(packed.astype(">u2").tobytes())


def read_data():
    try:
        with open(DATA_FILE, encoding="utf-8") as handle:
            return json.load(handle)
    except (OSError, ValueError):
        return {}


def arrow(draw, direction, box, color):
    left, top, right, bottom = box
    middle_x, middle_y = (left + right) // 2, (top + bottom) // 2
    shapes = {
        "left": [(left, middle_y), (middle_x, top), (middle_x, bottom)],
        "right": [(right, middle_y), (middle_x, top), (middle_x, bottom)],
        "straight": [(middle_x, top), (left, middle_y), (right, middle_y)],
    }
    if direction in shapes:
        draw.polygon(shapes[direction], fill=color)


def render(data, fonts):
    image = Image.new("RGB", (WIDTH, HEIGHT), (10, 12, 14))
    draw = ImageDraw.Draw(image)
    clock = time.strftime("%H:%M" if CLOCK_24H else "%-I:%M")
    draw.text((WIDTH - 10, 8), clock, font=fonts["clock"], fill=(230, 230, 230), anchor="ra")

    arrow(draw, data.get("turn"), (12, 14, 60, 62), (77, 163, 255))
    draw.text((72, 14), data.get("distance", "—"), font=fonts["big"], fill=(255, 255, 255))
    draw.text((72, 50), data.get("street", ""), font=fonts["small"], fill=(170, 178, 186))

    draw.line((10, 96, WIDTH - 10, 96), fill=(40, 46, 52), width=1)
    draw.text((12, 108), data.get("title", "—"), font=fonts["medium"], fill=(255, 255, 255))
    draw.text((12, 138), data.get("artist", ""), font=fonts["small"], fill=(170, 178, 186))
    return image


def main():
    fonts = {
        "clock": ImageFont.truetype(FONT_BOLD, 22),
        "big": ImageFont.truetype(FONT_BOLD, 30),
        "medium": ImageFont.truetype(FONT_BOLD, 20),
        "small": ImageFont.truetype(FONT_REGULAR, 16),
    }
    panel = Panel()
    last = None
    while True:
        data = read_data()
        key = (json.dumps(data, sort_keys=True), time.strftime("%H:%M"))
        if key != last:
            panel.show(render(data, fonts))
            last = key
        time.sleep(0.25)


if __name__ == "__main__":
    main()
