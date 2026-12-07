//! Presents the projection surface on one or more SPI panels.
//!
//! Prelude renders everything (CarPlay video, Android Auto video, the host
//! settings UI and the status screens) as packed NV12 at `SCREEN_WIDTH` x
//! `SCREEN_HEIGHT`. This presenter scales that frame onto the panel area,
//! converts it to RGB565 and writes it over SPI. With more than one panel
//! the area is split into equal vertical strips, one per panel, written in
//! parallel because each panel sits on its own SPI controller.
//!
//! Everything is configured through `PRELUDE_SPI_*` environment variables so
//! the same binary can be re-pointed at other pins or panels without a
//! rebuild. Defaults match one Waveshare 2" capacitive-touch LCD (ST7789,
//! 240x320) used in landscape as 320x240 on SPI0 of a Raspberry Pi Zero 2 W,
//! with the 800x480 picture letterboxed to 320x192.

use std::{env, fmt, io::Write, thread, time::Duration};

use gpiocdev::{Request, line::Value};
use spidev::{SpiModeFlags, Spidev, SpidevOptions};

const NV12_PLANE_RATIO_NUMERATOR: usize = 3;
const NV12_PLANE_RATIO_DENOMINATOR: usize = 2;
const BYTES_PER_PIXEL: usize = 2;
const MAXIMUM_PANELS: usize = 4;

const ST7789_SWRESET: u8 = 0x01;
const ST7789_SLPOUT: u8 = 0x11;
const ST7789_NORON: u8 = 0x13;
const ST7789_INVON: u8 = 0x21;
const ST7789_INVOFF: u8 = 0x20;
const ST7789_DISPON: u8 = 0x29;
const ST7789_CASET: u8 = 0x2a;
const ST7789_RASET: u8 = 0x2b;
const ST7789_RAMWR: u8 = 0x2c;
const ST7789_MADCTL: u8 = 0x36;
const ST7789_COLMOD: u8 = 0x3a;
const COLMOD_RGB565: u8 = 0x55;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScaleMode {
    /// Whole picture visible, black bars where the aspect ratios differ.
    Fit,
    /// Panel area filled, the overflow cropped evenly from both edges.
    Fill,
}

#[derive(Debug, Clone)]
struct PanelConfig {
    device: String,
    dc: u32,
}

#[derive(Debug, Clone)]
struct SpiDisplayConfig {
    panels: Vec<PanelConfig>,
    reset: u32,
    backlight: u32,
    gpio_chip: String,
    panel_width: usize,
    panel_height: usize,
    x_offset: u16,
    y_offset: u16,
    madctl: u8,
    invert: bool,
    speed_hz: u32,
    chunk_bytes: usize,
    scale: ScaleMode,
}

impl SpiDisplayConfig {
    fn from_env() -> Result<Self, String> {
        let devices = env_string("PRELUDE_SPI_DEVICES", "/dev/spidev0.0");
        let dc_lines = env_string("PRELUDE_SPI_DC", "25");
        let devices = split_list(&devices);
        let dc_lines = split_list(&dc_lines);
        if devices.is_empty() || devices.len() > MAXIMUM_PANELS {
            return Err(format!(
                "PRELUDE_SPI_DEVICES must list 1..={MAXIMUM_PANELS} SPI devices"
            ));
        }
        if devices.len() != dc_lines.len() {
            return Err(
                "PRELUDE_SPI_DC must list one GPIO per PRELUDE_SPI_DEVICES entry".to_owned(),
            );
        }
        let mut panels = Vec::with_capacity(devices.len());
        for (device, dc) in devices.iter().zip(&dc_lines) {
            panels.push(PanelConfig {
                device: (*device).to_owned(),
                dc: parse_number("PRELUDE_SPI_DC", dc)?,
            });
        }
        let scale = match env_string("PRELUDE_SPI_SCALE", "fit").trim() {
            "fit" => ScaleMode::Fit,
            "fill" => ScaleMode::Fill,
            other => return Err(format!("PRELUDE_SPI_SCALE={other} must be fit or fill")),
        };
        let config = Self {
            panels,
            reset: env_number("PRELUDE_SPI_RESET", 27)?,
            backlight: env_number("PRELUDE_SPI_BACKLIGHT", 13)?,
            gpio_chip: env_string("PRELUDE_SPI_GPIOCHIP", "/dev/gpiochip0"),
            panel_width: env_number("PRELUDE_SPI_PANEL_WIDTH", 320)?,
            panel_height: env_number("PRELUDE_SPI_PANEL_HEIGHT", 240)?,
            x_offset: env_number("PRELUDE_SPI_X_OFFSET", 0)?,
            y_offset: env_number("PRELUDE_SPI_Y_OFFSET", 0)?,
            madctl: env_number("PRELUDE_SPI_MADCTL", 0x60)?,
            invert: env_number::<u8>("PRELUDE_SPI_INVERT", 1)? != 0,
            speed_hz: env_number("PRELUDE_SPI_SPEED_HZ", 40_000_000)?,
            chunk_bytes: env_number("PRELUDE_SPI_CHUNK_BYTES", 4_096)?,
            scale,
        };
        if config.panel_width == 0 || config.panel_height == 0 {
            return Err("PRELUDE_SPI_PANEL_WIDTH and _HEIGHT must be non-zero".to_owned());
        }
        if config.chunk_bytes == 0 {
            return Err("PRELUDE_SPI_CHUNK_BYTES must be non-zero".to_owned());
        }
        let mut lines = vec![config.reset, config.backlight];
        lines.extend(config.panels.iter().map(|panel| panel.dc));
        for (index, line) in lines.iter().enumerate() {
            if lines[index + 1..].contains(line) {
                return Err(format!(
                    "GPIO line {line} is assigned to two SPI display signals"
                ));
            }
        }
        Ok(config)
    }
}

fn split_list(text: &str) -> Vec<&str> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect()
}

fn env_string(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn env_number<T: std::str::FromStr>(name: &str, default: T) -> Result<T, String> {
    match env::var(name) {
        Ok(text) => parse_number(name, &text),
        Err(_) => Ok(default),
    }
}

fn parse_number<T: std::str::FromStr>(name: &str, text: &str) -> Result<T, String> {
    let trimmed = text.trim();
    let parsed = if let Some(hex) = trimmed.strip_prefix("0x") {
        u64::from_str_radix(hex, 16)
            .ok()
            .and_then(|value| value.to_string().parse().ok())
    } else {
        trimmed.parse().ok()
    };
    parsed.ok_or_else(|| format!("{name}={trimmed} is not a valid number"))
}

/// One ST7789-class panel: its SPI device and its data/command line.
struct Panel {
    spi: Spidev,
    dc: Request,
    dc_line: u32,
    x_start: u16,
    y_start: u16,
    width: usize,
    height: usize,
    chunk_bytes: usize,
}

impl fmt::Debug for Panel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Panel")
            .field("dc_line", &self.dc_line)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Panel {
    fn open(config: &SpiDisplayConfig, panel: &PanelConfig) -> Result<Self, String> {
        let device = panel.device.as_str();
        let mut spi =
            Spidev::open(device).map_err(|error| format!("cannot open {device}: {error}"))?;
        let options = SpidevOptions::new()
            .bits_per_word(8)
            .max_speed_hz(config.speed_hz)
            .mode(SpiModeFlags::SPI_MODE_0)
            .build();
        spi.configure(&options)
            .map_err(|error| format!("cannot configure {device}: {error}"))?;
        let dc = Request::builder()
            .on_chip(config.gpio_chip.as_str())
            .with_consumer("prelude-spi-dc")
            .with_line(panel.dc)
            .as_output(Value::Inactive)
            .request()
            .map_err(|error| format!("cannot claim DC GPIO {}: {error}", panel.dc))?;
        Ok(Self {
            spi,
            dc,
            dc_line: panel.dc,
            x_start: config.x_offset,
            y_start: config.y_offset,
            width: config.panel_width,
            height: config.panel_height,
            chunk_bytes: config.chunk_bytes,
        })
    }

    fn set_dc(&mut self, data: bool) -> Result<(), String> {
        let value = if data { Value::Active } else { Value::Inactive };
        self.dc
            .set_value(self.dc_line, value)
            .map_err(|error| format!("cannot drive DC GPIO {}: {error}", self.dc_line))
    }

    fn command(&mut self, command: u8, parameters: &[u8]) -> Result<(), String> {
        self.set_dc(false)?;
        self.spi
            .write_all(&[command])
            .map_err(|error| format!("SPI command 0x{command:02x} failed: {error}"))?;
        if !parameters.is_empty() {
            self.set_dc(true)?;
            self.spi
                .write_all(parameters)
                .map_err(|error| format!("SPI parameters for 0x{command:02x} failed: {error}"))?;
        }
        Ok(())
    }

    fn initialize(&mut self, madctl: u8, invert: bool) -> Result<(), String> {
        self.command(ST7789_SWRESET, &[])?;
        thread::sleep(Duration::from_millis(150));
        self.command(ST7789_SLPOUT, &[])?;
        thread::sleep(Duration::from_millis(120));
        self.command(ST7789_COLMOD, &[COLMOD_RGB565])?;
        self.command(ST7789_MADCTL, &[madctl])?;
        self.command(if invert { ST7789_INVON } else { ST7789_INVOFF }, &[])?;
        self.command(ST7789_NORON, &[])?;
        thread::sleep(Duration::from_millis(10));
        self.command(ST7789_DISPON, &[])?;
        thread::sleep(Duration::from_millis(20));
        Ok(())
    }

    fn write_frame(&mut self, rgb565: &[u8]) -> Result<(), String> {
        let expected = self.width * self.height * BYTES_PER_PIXEL;
        if rgb565.len() != expected {
            return Err(format!(
                "panel frame is {} bytes, expected {expected}",
                rgb565.len()
            ));
        }
        let x_end = window_end(self.x_start, self.width)?;
        let y_end = window_end(self.y_start, self.height)?;
        let [xs_hi, xs_lo] = self.x_start.to_be_bytes();
        let [xe_hi, xe_lo] = x_end.to_be_bytes();
        let [ys_hi, ys_lo] = self.y_start.to_be_bytes();
        let [ye_hi, ye_lo] = y_end.to_be_bytes();
        self.command(ST7789_CASET, &[xs_hi, xs_lo, xe_hi, xe_lo])?;
        self.command(ST7789_RASET, &[ys_hi, ys_lo, ye_hi, ye_lo])?;
        self.command(ST7789_RAMWR, &[])?;
        self.set_dc(true)?;
        for chunk in rgb565.chunks(self.chunk_bytes) {
            self.spi
                .write_all(chunk)
                .map_err(|error| format!("SPI pixel write failed: {error}"))?;
        }
        Ok(())
    }
}

fn window_end(start: u16, length: usize) -> Result<u16, String> {
    let length = u16::try_from(length).map_err(|_| "panel dimension is too large".to_owned())?;
    start
        .checked_add(length)
        .and_then(|end| end.checked_sub(1))
        .ok_or_else(|| "panel window overflows the controller address range".to_owned())
}

/// Lookup tables from each pixel of the panel area back into the projection
/// frame. `None` marks a letterbox pixel that stays black.
#[derive(Debug)]
struct ScaleMap {
    source_x: Vec<Option<usize>>,
    source_y: Vec<Option<usize>>,
}

impl ScaleMap {
    fn new(
        mode: ScaleMode,
        source_width: usize,
        source_height: usize,
        width: usize,
        height: usize,
    ) -> Self {
        // Scale factor numerator/denominator in source pixels per panel pixel.
        let width_limits = source_width * height <= source_height * width;
        let use_width_ratio = match mode {
            ScaleMode::Fill => width_limits,
            ScaleMode::Fit => !width_limits,
        };
        let (numerator, denominator) = if use_width_ratio {
            (source_width, width)
        } else {
            (source_height, height)
        };
        let axis = |source: usize, target: usize| {
            // Picture size on this axis in panel pixels, centered.
            let picture = (source * denominator / numerator).min(target).max(1);
            let margin = (target - picture) / 2;
            let used = picture * numerator / denominator;
            let origin = source.saturating_sub(used) / 2;
            (0..target)
                .map(|index| {
                    if index < margin || index >= margin + picture {
                        return None;
                    }
                    let local = index - margin;
                    Some(
                        (origin + (local * numerator + numerator / 2) / denominator)
                            .min(source.saturating_sub(1)),
                    )
                })
                .collect::<Vec<_>>()
        };
        Self {
            source_x: axis(source_width, width),
            source_y: axis(source_height, height),
        }
    }
}

pub(crate) struct SpiSplitPresenter {
    panels: Vec<Panel>,
    frames: Vec<Vec<u8>>,
    // Held so the reset and backlight lines stay claimed and driven.
    control: Request,
    backlight: u32,
    source_width: usize,
    source_height: usize,
    map: ScaleMap,
}

impl fmt::Debug for SpiSplitPresenter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SpiSplitPresenter")
            .field("panels", &self.panels)
            .field("source_width", &self.source_width)
            .field("source_height", &self.source_height)
            .finish_non_exhaustive()
    }
}

impl SpiSplitPresenter {
    pub(crate) fn connect(width: usize, height: usize) -> Result<Self, String> {
        let config = SpiDisplayConfig::from_env()?;
        let control = Request::builder()
            .on_chip(config.gpio_chip.as_str())
            .with_consumer("prelude-spi-control")
            .with_lines(&[config.reset, config.backlight])
            .as_output(Value::Inactive)
            .request()
            .map_err(|error| {
                format!(
                    "cannot claim reset GPIO {} / backlight GPIO {}: {error}",
                    config.reset, config.backlight
                )
            })?;
        // All panels share one reset line: pulse it once.
        thread::sleep(Duration::from_millis(20));
        control
            .set_value(config.reset, Value::Active)
            .map_err(|error| format!("cannot release panel reset: {error}"))?;
        thread::sleep(Duration::from_millis(120));

        let mut panels = Vec::with_capacity(config.panels.len());
        for panel in &config.panels {
            let mut opened = Panel::open(&config, panel)?;
            opened.initialize(config.madctl, config.invert)?;
            panels.push(opened);
        }
        let panel_bytes = config.panel_width * config.panel_height * BYTES_PER_PIXEL;
        let area_width = config.panel_width * panels.len();
        let mut presenter = Self {
            frames: vec![vec![0; panel_bytes]; panels.len()],
            panels,
            control,
            backlight: config.backlight,
            source_width: width,
            source_height: height,
            map: ScaleMap::new(config.scale, width, height, area_width, config.panel_height),
        };
        presenter.flush()?;
        presenter
            .control
            .set_value(presenter.backlight, Value::Active)
            .map_err(|error| format!("cannot switch on the panel backlight: {error}"))?;
        Ok(presenter)
    }

    #[allow(clippy::unused_self)]
    pub(crate) fn is_closed(&self) -> bool {
        false
    }

    pub(crate) fn present_nv12(
        &mut self,
        y_plane: &[u8],
        uv_plane: &[u8],
        y_pitch: usize,
        uv_pitch: usize,
    ) -> Result<(), String> {
        self.convert(y_plane, uv_plane, y_pitch, uv_pitch)?;
        self.flush()
    }

    pub(crate) fn present_packed_nv12(&mut self, frame: &[u8]) -> Result<(), String> {
        let luma = self.source_width * self.source_height;
        let expected = luma * NV12_PLANE_RATIO_NUMERATOR / NV12_PLANE_RATIO_DENOMINATOR;
        if frame.len() != expected {
            return Err(format!(
                "packed NV12 frame is {} bytes, expected {expected}",
                frame.len()
            ));
        }
        let (y_plane, uv_plane) = frame.split_at(luma);
        self.convert(y_plane, uv_plane, self.source_width, self.source_width)?;
        self.flush()
    }

    pub(crate) fn clear(&mut self) -> Result<(), String> {
        for frame in &mut self.frames {
            frame.fill(0);
        }
        self.flush()
    }

    #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
    pub(crate) fn pump(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn convert(
        &mut self,
        y_plane: &[u8],
        uv_plane: &[u8],
        y_pitch: usize,
        uv_pitch: usize,
    ) -> Result<(), String> {
        let last_x = self.source_width.saturating_sub(1);
        let last_y = self.source_height.saturating_sub(1);
        if y_plane.len() < y_pitch * self.source_height
            || uv_plane.len() < uv_pitch * self.source_height.div_ceil(2)
            || y_pitch < self.source_width
            || uv_pitch < self.source_width
        {
            return Err("NV12 planes are smaller than the projection geometry".to_owned());
        }
        let Some(panel_width) = self.panels.first().map(|panel| panel.width) else {
            return Err("no SPI panel is configured".to_owned());
        };
        let row_bytes = panel_width * BYTES_PER_PIXEL;
        for (row, source_row) in self.map.source_y.iter().enumerate() {
            for (column, source_column) in self.map.source_x.iter().enumerate() {
                let pixel = match (source_row, source_column) {
                    (Some(sy), Some(sx)) => {
                        let (sy, sx) = (*sy, *sx);
                        let sy_next = (sy + 1).min(last_y);
                        let sx_next = (sx + 1).min(last_x);
                        // A 2x2 luma average keeps thin CarPlay text from
                        // sparkling when the frame is shrunk 2.5:1.
                        let luma = (u32::from(y_plane[sy * y_pitch + sx])
                            + u32::from(y_plane[sy * y_pitch + sx_next])
                            + u32::from(y_plane[sy_next * y_pitch + sx])
                            + u32::from(y_plane[sy_next * y_pitch + sx_next])
                            + 2)
                            / 4;
                        let chroma = (sy / 2) * uv_pitch + (sx / 2) * 2;
                        rgb565(luma, uv_plane[chroma], uv_plane[chroma + 1])
                    }
                    _ => 0,
                };
                let panel = column / panel_width;
                let local_column = column % panel_width;
                let offset = row * row_bytes + local_column * BYTES_PER_PIXEL;
                if let Some(frame) = self.frames.get_mut(panel) {
                    frame[offset..offset + BYTES_PER_PIXEL].copy_from_slice(&pixel.to_be_bytes());
                }
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        let Self { panels, frames, .. } = self;
        let mut pairs = panels.iter_mut().zip(frames.iter());
        let Some((first_panel, first_frame)) = pairs.next() else {
            return Ok(());
        };
        thread::scope(|scope| {
            let others = pairs
                .map(|(panel, frame)| scope.spawn(move || panel.write_frame(frame)))
                .collect::<Vec<_>>();
            let mut result = first_panel.write_frame(first_frame);
            for handle in others {
                let joined = handle
                    .join()
                    .unwrap_or_else(|_| Err("SPI panel writer panicked".to_owned()));
                result = result.and(joined);
            }
            result
        })
    }
}

impl Drop for SpiSplitPresenter {
    fn drop(&mut self) {
        let _ = self.control.set_value(self.backlight, Value::Inactive);
    }
}

/// BT.601 limited-range YCbCr to RGB565.
fn rgb565(luma: u32, u: u8, v: u8) -> u16 {
    let c = i32::try_from(luma).unwrap_or(255) - 16;
    let d = i32::from(u) - 128;
    let e = i32::from(v) - 128;
    let clamp = |value: i32| -> u16 { u16::try_from(value.clamp(0, 255)).unwrap_or(0) };
    let red = clamp((298 * c + 409 * e + 128) >> 8);
    let green = clamp((298 * c - 100 * d - 208 * e + 128) >> 8);
    let blue = clamp((298 * c + 516 * d + 128) >> 8);
    ((red & 0xf8) << 8) | ((green & 0xfc) << 3) | (blue >> 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture_span(map: &[Option<usize>]) -> (usize, usize) {
        let first = map.iter().position(Option::is_some).unwrap_or(map.len());
        let last = map.iter().rposition(Option::is_some).unwrap_or(0);
        (first, last)
    }

    #[test]
    fn fit_letterboxes_800x480_on_a_320x240_landscape_panel() {
        let map = ScaleMap::new(ScaleMode::Fit, 800, 480, 320, 240);
        assert_eq!(map.source_x.len(), 320);
        assert_eq!(map.source_y.len(), 240);
        assert!(map.source_x.iter().all(Option::is_some));
        // 192 picture rows centered: 24 black rows above and below.
        assert_eq!(picture_span(&map.source_y), (24, 215));
        assert_eq!(map.source_y[24], Some(1));
        assert_eq!(map.source_x[319], Some(798));
    }

    #[test]
    fn fill_crops_800x480_across_two_portrait_panels() {
        let map = ScaleMap::new(ScaleMode::Fill, 800, 480, 480, 284);
        assert!(map.source_x.iter().all(Option::is_some));
        assert!(map.source_y.iter().all(Option::is_some));
        assert!(map.source_y[0].is_some_and(|y| (2..=5).contains(&y)));
    }

    #[test]
    fn rgb565_maps_limited_range_black_and_white() {
        assert_eq!(rgb565(16, 128, 128), 0x0000);
        assert_eq!(rgb565(235, 128, 128), 0xffff);
    }

    #[test]
    fn window_end_rejects_overflow() {
        assert_eq!(window_end(0, 320), Ok(319));
        assert!(window_end(u16::MAX, 2).is_err());
    }
}
