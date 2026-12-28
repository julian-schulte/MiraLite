pub mod display;
pub mod protocol;
pub mod turing;
pub mod web;

use crate::config::AppConfig;
use crate::renderer::DashboardRenderer;
use anyhow::{Context, Result};
use display::{DisplayBackend, DisplayModel};
use hidapi::{HidApi, HidDevice};
use image::RgbaImage;
use protocol::{DEFAULT_PID, DEFAULT_VID, USAGE_PAGE_VENDOR};
use std::time::{Duration, Instant};
use turing::TuringSerialDevice;

#[derive(Debug, Clone)]
pub struct DeviceSummary {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub interface_number: i32,
    pub manufacturer: String,
    pub product: String,
    pub serial: String,
    pub path: String,
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionStatus {
    pub connected: bool,
    pub vid: u16,
    pub pid: u16,
    pub product: String,
    pub serial: String,
    pub frames_sent: u64,
    pub last_error: Option<String>,
}

pub fn list_hid_devices() -> Result<Vec<DeviceSummary>> {
    let api = HidApi::new().context("Failed to initialize HID API")?;
    let devices = api
        .device_list()
        .map(|d| DeviceSummary {
            vid: d.vendor_id(),
            pid: d.product_id(),
            usage_page: d.usage_page(),
            usage: d.usage(),
            interface_number: d.interface_number(),
            manufacturer: d.manufacturer_string().unwrap_or("").to_string(),
            product: d.product_string().unwrap_or("").to_string(),
            serial: d.serial_number().unwrap_or("").to_string(),
            path: d.path().to_string_lossy().to_string(),
        })
        .collect();
    Ok(devices)
}

pub struct D69Device {
    handle: HidDevice,
    pub summary: DeviceSummary,
    last_heartbeat: Instant,
}

impl D69Device {
    pub fn open(vid_override: Option<u16>, pid_override: Option<u16>) -> Result<Self> {
        let api = HidApi::new().context("Failed to initialize HID API")?;
        let target_vid = vid_override.unwrap_or(DEFAULT_VID);
        let target_pid = pid_override.unwrap_or(DEFAULT_PID);

        let info = api
            .device_list()
            .find(|d| {
                d.vendor_id() == target_vid
                    && d.product_id() == target_pid
                    && d.usage_page() == USAGE_PAGE_VENDOR
            })
            .or_else(|| {
                api.device_list()
                    .find(|d| d.vendor_id() == target_vid && d.product_id() == target_pid)
            })
            .with_context(|| {
                format!(
                    "Mirabox D69 not found (looking for VID=0x{target_vid:04X}, PID=0x{target_pid:04X})"
                )
            })?;

        let summary = DeviceSummary {
            vid: info.vendor_id(),
            pid: info.product_id(),
            usage_page: info.usage_page(),
            usage: info.usage(),
            interface_number: info.interface_number(),
            manufacturer: info.manufacturer_string().unwrap_or("").to_string(),
            product: info.product_string().unwrap_or("").to_string(),
            serial: info.serial_number().unwrap_or("").to_string(),
            path: info.path().to_string_lossy().to_string(),
        };

        let handle = info
            .open_device(&api)
            .with_context(|| format!("Failed to open HID device {}", summary.path))?;

        let dev = Self {
            handle,
            summary,
            last_heartbeat: Instant::now(),
        };
        let _ = dev.wake();
        let _ = dev.set_screen_mode(false);
        let _ = dev.set_status(0);
        let _ = dev.heartbeat();
        Ok(dev)
    }

    fn write_report(&self, packet: &[u8]) -> Result<()> {
        let written = self
            .handle
            .write(packet)
            .context("hid_write failed")?;
        if written == 0 {
            anyhow::bail!("hid_write wrote 0 bytes");
        }
        Ok(())
    }

    pub fn wake(&self) -> Result<()> {
        self.write_report(&protocol::build_wake())
    }

    pub fn sleep(&self) -> Result<()> {
        self.write_report(&protocol::build_sleep())
    }

    pub fn set_brightness(&self, pct: u8) -> Result<()> {
        self.write_report(&protocol::build_brightness(pct))
    }

    pub fn clear(&self) -> Result<()> {
        self.write_report(&protocol::build_clear())
    }

    pub fn set_status(&self, status: u8) -> Result<()> {
        self.write_report(&protocol::build_set_status(status))
    }

    pub fn set_screen_mode(&self, extended: bool) -> Result<()> {
        self.write_report(&protocol::build_screen_mode(extended))
    }

    pub fn read_reply(&self, timeout_ms: i32) -> Result<Option<Vec<u8>>> {
        let mut buf = vec![0u8; 513];
        let n = self
            .handle
            .read_timeout(&mut buf, timeout_ms)
            .context("hid_read_timeout failed")?;
        if n == 0 {
            Ok(None)
        } else {
            buf.truncate(n);
            Ok(Some(buf))
        }
    }

    pub fn handshake(&self) -> Result<()> {
        self.write_report(&protocol::build_handshake())
    }

    pub fn heartbeat(&self) -> Result<()> {
        self.write_report(&protocol::build_heartbeat())
    }

    pub fn heartbeat_if_due(&mut self) -> Result<()> {
        if self.last_heartbeat.elapsed() >= Duration::from_secs(5) {
            self.write_report(&protocol::build_heartbeat())?;
            self.last_heartbeat = Instant::now();
        }
        Ok(())
    }

    pub fn send_jpeg_frame(&self, jpeg_bytes: &[u8], width: u16, height: u16) -> Result<()> {
        self.send_jpeg_frame_raw(
            jpeg_bytes,
            protocol::D69_SCREEN_TARGET_ID,
            width,
            height,
            true,
        )
    }

    pub fn write_packets(&self, packets: &[Vec<u8>]) -> Result<()> {
        for pkt in packets {
            self.write_report(pkt)?;
        }
        Ok(())
    }

    pub fn send_jpeg_frame_raw(
        &self,
        jpeg_bytes: &[u8],
        target_id: u8,
        width: u16,
        height: u16,
        with_commit: bool,
    ) -> Result<()> {
        let mut packets =
            protocol::build_image_packets_no_commit(jpeg_bytes, target_id, width, height);
        if with_commit {
            packets.push(protocol::build_commit());
        }
        self.write_packets(&packets)
    }
}

impl DisplayBackend for D69Device {
    fn summary(&self) -> &DeviceSummary {
        &self.summary
    }

    fn wake(&mut self) -> Result<()> {
        D69Device::wake(self)
    }

    fn sleep(&mut self) -> Result<()> {
        D69Device::sleep(self)
    }

    fn set_brightness(&mut self, pct: u8) -> Result<()> {
        D69Device::set_brightness(self, pct)
    }

    fn heartbeat_if_due(&mut self) -> Result<()> {
        D69Device::heartbeat_if_due(self)
    }

    fn send_frame(
        &mut self,
        canvas: &RgbaImage,
        cfg: &AppConfig,
        renderer: &DashboardRenderer,
    ) -> Result<()> {
        let (jpeg, w, h) = renderer.encode_for_hardware(canvas, cfg)?;
        self.send_jpeg_frame(&jpeg, w, h)
    }
}

/// Open the hardware display backend matching `cfg.device.model`.
/// Returns `Ok(None)` for virtual/network targets (`MonitorWindow`, `WebDisplay`).
pub fn open_hardware_backend(cfg: &AppConfig) -> Result<Option<Box<dyn DisplayBackend>>> {
    match cfg.device.model {
        DisplayModel::MiraboxD69 => {
            let dev = D69Device::open(cfg.device.vid, cfg.device.pid)?;
            Ok(Some(Box::new(dev)))
        }
        DisplayModel::Turing35 | DisplayModel::Turing88 => {
            let dev = TuringSerialDevice::open(cfg.device.model, &cfg.device.serial_port)?;
            Ok(Some(Box::new(dev)))
        }
        DisplayModel::MonitorWindow | DisplayModel::WebDisplay => Ok(None),
    }
}
