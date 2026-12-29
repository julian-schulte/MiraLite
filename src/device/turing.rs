//! Turing Smart Screen (3.5" Rev A & 8.8" Rev B) USB-Serial driver.
//!
//! Implements the documented open-source USB-Serial RGB565 wire protocols:
//! - **Rev A (3.5", native 320×480):** 6-byte packed command frames (`SCREEN_OFF=108`,
//!   `SCREEN_ON=109`, `SET_BRIGHTNESS=110` inverted 255→0, `SET_ORIENTATION=121`,
//!   `DISPLAY_BITMAP=197` + RGB565 little-endian pixels).
//! - **Rev B (8.8", native 480×1920):** 10-byte framed commands (`0xC1` hello,
//!   `0xCE` brightness, `0xCC` bitmap header + RGB565 little-endian pixels).

use crate::config::{AppConfig, Orientation};
use crate::device::display::{DisplayBackend, DisplayModel};
use crate::device::DeviceSummary;
use crate::renderer::DashboardRenderer;
use anyhow::{bail, Context, Result};
use image::imageops;
use image::RgbaImage;
use serialport::{SerialPort, SerialPortType};
use std::io::Write;
use std::time::Duration;

// Known USB-Serial VIDs used by Turing Smart Screen / XuanFang CH340 & STM32 CDC panels
const VID_WCH_CH340: u16 = 0x1A86;
const VID_STM32_CDC: u16 = 0x0483;

// Rev A (3.5") command opcodes
const REVA_SCREEN_OFF: u8 = 108;
const REVA_SCREEN_ON: u8 = 109;
const REVA_SET_BRIGHTNESS: u8 = 110;
const REVA_SET_ORIENTATION: u8 = 121;
const REVA_DISPLAY_BITMAP: u8 = 197;

// Rev B (8.8") command opcodes
const REVB_HELLO: [u8; 10] = [0xC1, 0xEF, 0x69, 0xEF, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC1];
const REVB_BRIGHTNESS_CMD: u8 = 0xCE;
const REVB_BITMAP_CMD: u8 = 0xCC;

#[derive(Debug, Clone)]
pub struct SerialPortSummary {
    pub port_name: String,
    pub vid: u16,
    pub pid: u16,
    pub product: String,
    pub likely_turing: bool,
}

pub fn list_serial_ports() -> Vec<SerialPortSummary> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in ports {
        let (vid, pid, product, likely_turing) = match p.port_type {
            SerialPortType::UsbPort(info) => {
                let prod = info.product.unwrap_or_default();
                let prod_lc = prod.to_ascii_lowercase();
                let likely = info.vid == VID_WCH_CH340
                    || info.vid == VID_STM32_CDC
                    || prod_lc.contains("ch340")
                    || prod_lc.contains("turing")
                    || prod_lc.contains("usbmonitor")
                    || prod_lc.contains("usb-serial");
                (info.vid, info.pid, prod, likely)
            }
            _ => (0, 0, String::new(), false),
        };
        out.push(SerialPortSummary {
            port_name: p.port_name,
            vid,
            pid,
            product,
            likely_turing,
        });
    }
    out.sort_by(|a, b| {
        b.likely_turing
            .cmp(&a.likely_turing)
            .then_with(|| a.port_name.cmp(&b.port_name))
    });
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuringRevision {
    RevA35,
    RevB88,
}

impl TuringRevision {
    pub fn from_model(model: DisplayModel) -> Option<Self> {
        match model {
            DisplayModel::Turing35 => Some(Self::RevA35),
            DisplayModel::Turing88 => Some(Self::RevB88),
            _ => None,
        }
    }

    pub fn native_size(self) -> (u32, u32) {
        match self {
            TuringRevision::RevA35 => (320, 480),
            TuringRevision::RevB88 => (480, 1920),
        }
    }
}

/// Build a 6-byte Turing Rev A (3.5") command packet encoding `(cmd, x, y, ex, ey)`.
pub fn build_reva_cmd(cmd: u8, x: u16, y: u16, ex: u16, ey: u16) -> [u8; 6] {
    [
        (x >> 2) as u8,
        (((x & 3) << 6) | (y >> 4)) as u8,
        (((y & 15) << 4) | (ex >> 6)) as u8,
        (((ex & 63) << 2) | (ey >> 8)) as u8,
        (ey & 255) as u8,
        cmd,
    ]
}

/// Build a 16-byte Turing Rev A `SET_ORIENTATION` packet.
pub fn build_reva_orientation(orientation: u8, width: u16, height: u16) -> [u8; 16] {
    let mut pkt = [0u8; 16];
    pkt[5] = REVA_SET_ORIENTATION;
    pkt[6] = orientation + 100;
    pkt[7] = (width >> 8) as u8;
    pkt[8] = (width & 0xFF) as u8;
    pkt[9] = (height >> 8) as u8;
    pkt[10] = (height & 0xFF) as u8;
    pkt
}

/// Rev A brightness is inverted: `100% -> 0` (brightest), `0% -> 255` (darkest).
pub fn reva_brightness_level(pct: u8) -> u8 {
    let clamped = pct.min(100) as u16;
    (255 - ((clamped * 255) / 100)) as u8
}

/// Build a 10-byte Turing Rev B (8.8") brightness packet.
pub fn build_revb_brightness(pct: u8) -> [u8; 10] {
    let level = ((pct.min(100) as u16 * 255) / 100) as u8;
    [
        REVB_BRIGHTNESS_CMD,
        0xEF,
        0x69,
        0xEF,
        0x00,
        0x00,
        0x00,
        0x00,
        level,
        REVB_BRIGHTNESS_CMD,
    ]
}

/// Build a 10-byte Turing Rev B (8.8") bitmap rect header.
pub fn build_revb_bitmap_header(x: u16, y: u16, ex: u16, ey: u16) -> [u8; 10] {
    [
        REVB_BITMAP_CMD,
        (x >> 8) as u8,
        (x & 0xFF) as u8,
        (y >> 8) as u8,
        (y & 0xFF) as u8,
        (ex >> 8) as u8,
        (ex & 0xFF) as u8,
        (ey >> 8) as u8,
        (ey & 0xFF) as u8,
        REVB_BITMAP_CMD,
    ]
}

/// Convert an `RgbaImage` into packed RGB565 little-endian pixel bytes.
pub fn encode_rgb565_le(img: &RgbaImage) -> Vec<u8> {
    let raw = img.as_raw();
    let mut out = Vec::with_capacity((raw.len() / 4) * 2);
    for px in raw.as_chunks::<4>().0 {
        let r = (px[0] as u16) >> 3;
        let g = (px[1] as u16) >> 2;
        let b = (px[2] as u16) >> 3;
        let rgb565 = (r << 11) | (g << 5) | b;
        out.push((rgb565 & 0xFF) as u8);
        out.push((rgb565 >> 8) as u8);
    }
    out
}

pub struct TuringSerialDevice {
    port: Box<dyn SerialPort>,
    rev: TuringRevision,
    summary: DeviceSummary,
    last_brightness: u8,
    last_orientation: Option<Orientation>,
}

impl TuringSerialDevice {
    pub fn open(model: DisplayModel, port_override: &str) -> Result<Self> {
        let Some(rev) = TuringRevision::from_model(model) else {
            bail!("Model {model:?} is not a Turing USB-Serial panel");
        };

        let ports = list_serial_ports();
        let chosen = if !port_override.trim().is_empty() {
            let trimmed = port_override.trim();
            ports
                .into_iter()
                .find(|p| p.port_name.eq_ignore_ascii_case(trimmed))
                .unwrap_or_else(|| SerialPortSummary {
                    port_name: trimmed.to_string(),
                    vid: 0,
                    pid: 0,
                    product: "Custom Serial Port".to_string(),
                    likely_turing: true,
                })
        } else {
            ports
                .into_iter()
                .find(|p| p.likely_turing)
                .context("No Turing Smart Screen USB-Serial port detected (select a COM port in Settings)")?
        };

        let mut port = serialport::new(&chosen.port_name, 115_200)
            .timeout(Duration::from_millis(1200))
            .open()
            .with_context(|| format!("Failed to open serial port {}", chosen.port_name))?;

        let _ = port.write_data_terminal_ready(true);
        let _ = port.write_request_to_send(true);

        if rev == TuringRevision::RevB88 {
            let _ = port.write_all(&REVB_HELLO);
            let _ = port.flush();
        }

        let summary = DeviceSummary {
            vid: chosen.vid,
            pid: chosen.pid,
            usage_page: 0,
            usage: 0,
            interface_number: 0,
            manufacturer: "Turing Smart Screen".to_string(),
            product: if chosen.product.is_empty() {
                format!("{} ({})", model.profile().short_name, chosen.port_name)
            } else {
                format!("{} ({})", chosen.product, chosen.port_name)
            },
            serial: chosen.port_name.clone(),
            path: chosen.port_name,
        };

        Ok(Self {
            port,
            rev,
            summary,
            last_brightness: 80,
            last_orientation: None,
        })
    }

    fn write_chunks(&mut self, bytes: &[u8]) -> Result<()> {
        for chunk in bytes.chunks(8192) {
            self.port
                .write_all(chunk)
                .context("Turing serial write failed")?;
        }
        self.port.flush().context("Turing serial flush failed")?;
        Ok(())
    }
}

impl DisplayBackend for TuringSerialDevice {
    fn summary(&self) -> &DeviceSummary {
        &self.summary
    }

    fn wake(&mut self) -> Result<()> {
        match self.rev {
            TuringRevision::RevA35 => {
                let pkt = build_reva_cmd(REVA_SCREEN_ON, 0, 0, 0, 0);
                self.write_chunks(&pkt)
            }
            TuringRevision::RevB88 => {
                let pkt = build_revb_brightness(self.last_brightness.max(10));
                self.write_chunks(&pkt)
            }
        }
    }

    fn sleep(&mut self) -> Result<()> {
        match self.rev {
            TuringRevision::RevA35 => {
                let pkt = build_reva_cmd(REVA_SCREEN_OFF, 0, 0, 0, 0);
                self.write_chunks(&pkt)
            }
            TuringRevision::RevB88 => {
                let pkt = build_revb_brightness(0);
                self.write_chunks(&pkt)
            }
        }
    }

    fn set_brightness(&mut self, pct: u8) -> Result<()> {
        self.last_brightness = pct.min(100);
        match self.rev {
            TuringRevision::RevA35 => {
                let level = reva_brightness_level(self.last_brightness) as u16;
                let pkt = build_reva_cmd(REVA_SET_BRIGHTNESS, level, 0, 0, 0);
                self.write_chunks(&pkt)
            }
            TuringRevision::RevB88 => {
                let pkt = build_revb_brightness(self.last_brightness);
                self.write_chunks(&pkt)
            }
        }
    }

    fn heartbeat_if_due(&mut self) -> Result<()> {
        Ok(())
    }

    fn send_frame(
        &mut self,
        canvas: &RgbaImage,
        cfg: &AppConfig,
        _renderer: &DashboardRenderer,
    ) -> Result<()> {
        let (nw, nh) = self.rev.native_size();
        match self.rev {
            TuringRevision::RevA35 => {
                if self.last_orientation != Some(cfg.device.orientation) {
                    let (ori_code, ow, oh) = match cfg.device.orientation {
                        Orientation::Landscape => (2u8, nh as u16, nw as u16),
                        Orientation::Portrait => (0u8, nw as u16, nh as u16),
                    };
                    let pkt = build_reva_orientation(ori_code, ow, oh);
                    self.write_chunks(&pkt)?;
                    self.last_orientation = Some(cfg.device.orientation);
                }
                let (tw, th) = match cfg.device.orientation {
                    Orientation::Landscape => (nh, nw),
                    Orientation::Portrait => (nw, nh),
                };
                let frame = if canvas.width() == tw && canvas.height() == th {
                    canvas.clone()
                } else {
                    imageops::resize(canvas, tw, th, imageops::FilterType::Triangle)
                };
                let hdr = build_reva_cmd(
                    REVA_DISPLAY_BITMAP,
                    0,
                    0,
                    (tw - 1) as u16,
                    (th - 1) as u16,
                );
                self.write_chunks(&hdr)?;
                let pixels = encode_rgb565_le(&frame);
                self.write_chunks(&pixels)
            }
            TuringRevision::RevB88 => {
                // Native panel is 480x1920 portrait; rotate landscape 90 deg CW if configured
                let oriented = if cfg.device.orientation == Orientation::Landscape
                    && cfg.device.rotate_landscape_for_hardware
                {
                    imageops::rotate90(canvas)
                } else {
                    canvas.clone()
                };
                let frame = if oriented.width() == nw && oriented.height() == nh {
                    oriented
                } else {
                    imageops::resize(&oriented, nw, nh, imageops::FilterType::Triangle)
                };
                let hdr = build_revb_bitmap_header(0, 0, (nw - 1) as u16, (nh - 1) as u16);
                self.write_chunks(&hdr)?;
                let pixels = encode_rgb565_le(&frame);
                self.write_chunks(&pixels)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reva_command_bit_packing_and_brightness_match_spec() {
        let pkt = build_reva_cmd(REVA_DISPLAY_BITMAP, 0, 0, 479, 319);
        assert_eq!(pkt[5], REVA_DISPLAY_BITMAP);
        assert_eq!(pkt[0], 0);
        // ex=479 (0b111011111), ey=319 (0b100111111)
        assert_eq!(pkt[2], (479u16 >> 6) as u8);
        assert_eq!(pkt[3], (((479u16 & 63) << 2) | (319u16 >> 8)) as u8);
        assert_eq!(pkt[4], (319u16 & 255) as u8);

        assert_eq!(reva_brightness_level(100), 0);
        assert_eq!(reva_brightness_level(0), 255);
        assert_eq!(reva_brightness_level(50), 128);
    }

    #[test]
    fn revb_headers_and_rgb565_encoder_are_exact() {
        let br = build_revb_brightness(100);
        assert_eq!(br[0], 0xCE);
        assert_eq!(br[8], 255);
        assert_eq!(br[9], 0xCE);

        let bm = build_revb_bitmap_header(0, 0, 479, 1919);
        assert_eq!(bm[0], 0xCC);
        assert_eq!(u16::from_be_bytes([bm[5], bm[6]]), 479);
        assert_eq!(u16::from_be_bytes([bm[7], bm[8]]), 1919);

        // Pure red (255,0,0) -> 0xF800 -> LE [0x00, 0xF8]
        // Pure green (0,255,0) -> 0x07E0 -> LE [0xE0, 0x07]
        // Pure blue (0,0,255) -> 0x001F -> LE [0x1F, 0x00]
        let mut img = RgbaImage::new(3, 1);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(1, 0, image::Rgba([0, 255, 0, 255]));
        img.put_pixel(2, 0, image::Rgba([0, 0, 255, 255]));
        assert_eq!(encode_rgb565_le(&img), vec![0x00, 0xF8, 0xE0, 0x07, 0x1F, 0x00]);
    }
}
