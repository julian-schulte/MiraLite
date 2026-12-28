use std::process::Command;
use std::time::{Duration, Instant};
use sysinfo::{Components, Networks, System};

#[derive(Debug, Clone, Default)]
pub struct SysmonState {
    pub cpu_usage: f32,
    pub cpu_history: Vec<f32>,
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub gpu_usage: Option<f32>,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_percent: f32,
    pub net_down_kbps: f32,
    pub net_up_kbps: f32,
}

pub struct SysmonCollector {
    sys: System,
    networks: Networks,
    components: Components,
    last_sample: Instant,
    last_components_poll: Instant,
    last_gpu_poll: Instant,
    cached_cpu_temp: Option<f32>,
    cached_gpu: (Option<f32>, Option<f32>),
    cached_state: Option<SysmonState>,
    cpu_history: Vec<f32>,
}

impl SysmonCollector {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let networks = Networks::new_with_refreshed_list();
        let components = Components::new_with_refreshed_list();
        Self {
            sys,
            networks,
            components,
            last_sample: Instant::now() - Duration::from_secs(2),
            last_components_poll: Instant::now() - Duration::from_secs(10),
            last_gpu_poll: Instant::now() - Duration::from_secs(10),
            cached_cpu_temp: None,
            cached_gpu: (None, None),
            cached_state: None,
            cpu_history: Vec::with_capacity(48),
        }
    }

    /// Returns `(state, refreshed)` throttled to 1 Hz so high-FPS render loops never hammer OS sensors.
    pub fn sample_throttled(&mut self) -> (SysmonState, bool) {
        if let Some(ref cached) = self.cached_state {
            if self.last_sample.elapsed() < Duration::from_secs(1) {
                return (cached.clone(), false);
            }
        }
        let fresh = self.sample();
        self.cached_state = Some(fresh.clone());
        (fresh, true)
    }

    pub fn sample(&mut self) -> SysmonState {
        let elapsed = self.last_sample.elapsed().as_secs_f32().max(0.25);
        self.last_sample = Instant::now();

        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.networks.refresh();

        if self.last_components_poll.elapsed() >= Duration::from_secs(2) {
            self.components.refresh();
            self.cached_cpu_temp = self
                .components
                .iter()
                .find(|c| {
                    let l = c.label().to_lowercase();
                    l.contains("cpu")
                        || l.contains("package")
                        || l.contains("tctl")
                        || l.contains("core")
                })
                .map(|c| c.temperature())
                .filter(|t| *t > 1.0 && *t < 130.0);
            self.last_components_poll = Instant::now();
        }
        let cpu_temp = self.cached_cpu_temp;

        let cpu_usage = self.sys.global_cpu_usage();
        let ram_total = self.sys.total_memory() as f64;
        let ram_used = self.sys.used_memory() as f64;
        let ram_total_gb = (ram_total / 1_073_741_824.0) as f32;
        let ram_used_gb = (ram_used / 1_073_741_824.0) as f32;
        let ram_percent = if ram_total > 0.0 {
            ((ram_used / ram_total) * 100.0) as f32
        } else {
            0.0
        };

        let mut rx_bytes = 0u64;
        let mut tx_bytes = 0u64;
        for (_, data) in self.networks.iter() {
            rx_bytes += data.received();
            tx_bytes += data.transmitted();
        }
        let net_down_kbps = (rx_bytes as f32 / 1024.0) / elapsed;
        let net_up_kbps = (tx_bytes as f32 / 1024.0) / elapsed;

        if self.last_gpu_poll.elapsed() >= Duration::from_secs(3) {
            self.cached_gpu = query_nvidia_gpu();
            self.last_gpu_poll = Instant::now();
        }

        if self.cpu_history.len() >= 48 {
            self.cpu_history.remove(0);
        }
        self.cpu_history.push(cpu_usage.clamp(0.0, 100.0));

        SysmonState {
            cpu_usage,
            cpu_history: self.cpu_history.clone(),
            cpu_temp,
            gpu_temp: self.cached_gpu.0,
            gpu_usage: self.cached_gpu.1,
            ram_used_gb,
            ram_total_gb,
            ram_percent,
            net_down_kbps,
            net_up_kbps,
        }
    }
}

pub fn format_rate(kbps: f32) -> String {
    if kbps >= 1024.0 {
        format!("{:.1} MB/s", kbps / 1024.0)
    } else {
        format!("{:.0} KB/s", kbps)
    }
}

fn query_nvidia_gpu() -> (Option<f32>, Option<f32>) {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=temperature.gpu,utilization.gpu",
        "--format=csv,noheader,nounits",
    ]);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let Ok(output) = cmd.output() else {
        return (None, None);
    };
    if !output.status.success() {
        return (None, None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let Some(line) = text.lines().next() else {
        return (None, None);
    };
    let mut parts = line.split(',').map(|s| s.trim());
    let temp = parts.next().and_then(|s| s.parse::<f32>().ok());
    let util = parts.next().and_then(|s| s.parse::<f32>().ok());
    (temp, util)
}
