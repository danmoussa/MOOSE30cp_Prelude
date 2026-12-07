#!/usr/bin/env python3
"""Touch for Prelude from the Waveshare 2" screen's CST816D controller.

Reads the CST816D over I2C and creates a virtual multitouch device named
"prelude-touch" in the coordinate space Prelude's input parser expects (the
Car Thing's 480x800 portrait panel, which Prelude rotates by 270 degrees).

  raw touch (panel native 240x320 portrait)
    -> screen (320x240 landscape, as the display is driven)
    -> CarPlay frame (800x480; the picture is letterboxed to 320x192)
    -> Car Thing panel coordinates (x 0..479, y 0..799)

Run with --calibrate to print every stage while you tap the corners.
Settings come from /etc/default/prelude-touch.
"""

import argparse
import glob
import os
import sys
import time

import gpiod
from gpiod.line import Direction, Value
from evdev import AbsInfo, UInput, ecodes as e
from smbus2 import SMBus, i2c_msg


def env_int(name, default):
    return int(os.environ.get(name, str(default)), 0)


def find_i2c_bus():
    """TOUCH_I2C_BUS is a bus number, or "auto" to find the adapter whose
    sysfs path contains TOUCH_I2C_CONTROLLER (bus numbers vary by board)."""
    spec = os.environ.get("TOUCH_I2C_BUS", "1").strip()
    if spec != "auto":
        return int(spec, 0)
    controller = os.environ.get("TOUCH_I2C_CONTROLLER", "5002400")
    for path in sorted(glob.glob("/sys/class/i2c-adapter/i2c-*")):
        if controller in os.path.realpath(path):
            return int(path.rsplit("-", 1)[1])
    raise SystemExit(f"no I2C adapter matches {controller}; is the I2C overlay enabled?")


I2C_BUS = find_i2c_bus()
I2C_ADDRESS = env_int("TOUCH_I2C_ADDRESS", 0x15)
RESET_GPIO = env_int("TOUCH_RESET_GPIO", 17)
GPIO_CHIP = os.environ.get("TOUCH_GPIOCHIP", "/dev/gpiochip0")
POLL_HZ = env_int("TOUCH_POLL_HZ", 100)

RAW_WIDTH = env_int("TOUCH_RAW_WIDTH", 240)
RAW_HEIGHT = env_int("TOUCH_RAW_HEIGHT", 320)
SWAP_XY = env_int("TOUCH_SWAP_XY", 1)
INVERT_X = env_int("TOUCH_INVERT_X", 0)
INVERT_Y = env_int("TOUCH_INVERT_Y", 1)

SCREEN_WIDTH = env_int("TOUCH_SCREEN_WIDTH", 320)
SCREEN_HEIGHT = env_int("TOUCH_SCREEN_HEIGHT", 240)
PICTURE_LEFT = env_int("TOUCH_PICTURE_LEFT", 0)
PICTURE_TOP = env_int("TOUCH_PICTURE_TOP", 24)
PICTURE_WIDTH = env_int("TOUCH_PICTURE_WIDTH", 320)
PICTURE_HEIGHT = env_int("TOUCH_PICTURE_HEIGHT", 192)

FRAME_WIDTH, FRAME_HEIGHT = 800, 480
PANEL_X_MAX, PANEL_Y_MAX = 479, 799


def reset_controller():
    request = gpiod.request_lines(
        GPIO_CHIP,
        consumer="prelude-touch-reset",
        config={RESET_GPIO: gpiod.LineSettings(direction=Direction.OUTPUT, output_value=Value.INACTIVE)},
    )
    time.sleep(0.01)
    request.set_value(RESET_GPIO, Value.ACTIVE)
    time.sleep(0.05)
    return request


def read_touch(bus):
    """Returns (x, y) in raw panel coordinates, or None when not touched."""
    try:
        write = i2c_msg.write(I2C_ADDRESS, [0x01])
        read = i2c_msg.read(I2C_ADDRESS, 6)
        bus.i2c_rdwr(write, read)
    except OSError:
        # The CST816 sleeps and NACKs while nobody touches it.
        return None
    _gesture, fingers, x_high, x_low, y_high, y_low = list(read)
    if fingers == 0:
        return None
    return ((x_high & 0x0F) << 8) | x_low, ((y_high & 0x0F) << 8) | y_low


def raw_to_screen(x, y):
    width, height = RAW_WIDTH, RAW_HEIGHT
    if SWAP_XY:
        x, y = y, x
        width, height = height, width
    if INVERT_X:
        x = width - 1 - x
    if INVERT_Y:
        y = height - 1 - y
    x = x * SCREEN_WIDTH // width
    y = y * SCREEN_HEIGHT // height
    return x, y


def screen_to_frame(x, y):
    local_x, local_y = x - PICTURE_LEFT, y - PICTURE_TOP
    if not (0 <= local_x < PICTURE_WIDTH and 0 <= local_y < PICTURE_HEIGHT):
        return None  # tap landed on a letterbox bar
    return local_x * FRAME_WIDTH // PICTURE_WIDTH, local_y * FRAME_HEIGHT // PICTURE_HEIGHT


def frame_to_panel(x, y):
    # Inverse of platform_superbird::transform_rotate_270.
    return PANEL_X_MAX - y, x


def create_device():
    capabilities = {
        e.EV_KEY: [e.BTN_TOUCH],
        e.EV_ABS: [
            (e.ABS_MT_SLOT, AbsInfo(0, 0, 1, 0, 0, 0)),
            (e.ABS_MT_TRACKING_ID, AbsInfo(0, 0, 65535, 0, 0, 0)),
            (e.ABS_MT_POSITION_X, AbsInfo(0, 0, PANEL_X_MAX, 0, 0, 0)),
            (e.ABS_MT_POSITION_Y, AbsInfo(0, 0, PANEL_Y_MAX, 0, 0, 0)),
        ],
    }
    return UInput(capabilities, name="prelude-touch", input_props=[e.INPUT_PROP_DIRECT])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--calibrate", action="store_true", help="print each mapping stage")
    arguments = parser.parse_args()

    _reset = reset_controller()
    device = create_device()
    tracking_id = 0
    touching = False
    interval = 1.0 / POLL_HZ
    with SMBus(I2C_BUS) as bus:
        while True:
            raw = read_touch(bus)
            panel = None
            if raw is not None:
                screen = raw_to_screen(*raw)
                frame = screen_to_frame(*screen)
                if frame is not None:
                    panel = frame_to_panel(*frame)
                if arguments.calibrate:
                    print(f"raw={raw} screen={screen} carplay={frame} prelude={panel}", flush=True)
            if panel is not None:
                device.write(e.EV_ABS, e.ABS_MT_SLOT, 0)
                if not touching:
                    tracking_id = (tracking_id + 1) % 65536
                    device.write(e.EV_ABS, e.ABS_MT_TRACKING_ID, tracking_id)
                device.write(e.EV_ABS, e.ABS_MT_POSITION_X, panel[0])
                device.write(e.EV_ABS, e.ABS_MT_POSITION_Y, panel[1])
                if not touching:
                    device.write(e.EV_KEY, e.BTN_TOUCH, 1)
                device.syn()
                touching = True
            elif touching:
                device.write(e.EV_ABS, e.ABS_MT_SLOT, 0)
                device.write(e.EV_ABS, e.ABS_MT_TRACKING_ID, -1)
                device.write(e.EV_KEY, e.BTN_TOUCH, 0)
                device.syn()
                touching = False
            time.sleep(interval)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(0)
