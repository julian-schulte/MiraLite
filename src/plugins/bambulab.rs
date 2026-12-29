//! Bambu Lab X2D / H2D local LAN MQTT client.
//!
//! Connects over TLS to `mqtts://<ip>:8883` using username `bblp` and the
//! printer's LAN Access Code. Accepts the printer's self-signed LAN certificate.
//! Subscribes to `device/<serial>/report` and requests an initial `pushall`.

use crate::config::BambuConfig;
use crate::i18n::{self, Language};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, TlsConfiguration, Transport};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

#[derive(Debug, Clone)]
pub struct BambuState {
    pub printer_name: String,
    pub connected: bool,
    pub gcode_state: String,
    pub subtask_name: String,
    pub mc_percent: u8,
    pub remaining_minutes: u32,
    pub layer_num: u32,
    pub total_layer_num: u32,
    pub nozzle_temp: f32,
    pub nozzle_target: f32,
    pub nozzle_temp_2: Option<f32>,
    pub bed_temp: f32,
    pub bed_target: f32,
    pub chamber_temp: Option<f32>,
    pub ams_active_tray: Option<String>,
    pub last_error: Option<String>,
}

impl Default for BambuState {
    fn default() -> Self {
        Self {
            printer_name: "Bambu Lab X2D".to_string(),
            connected: false,
            gcode_state: "OFFLINE".to_string(),
            subtask_name: String::new(),
            mc_percent: 0,
            remaining_minutes: 0,
            layer_num: 0,
            total_layer_num: 0,
            nozzle_temp: 0.0,
            nozzle_target: 0.0,
            nozzle_temp_2: None,
            bed_temp: 0.0,
            bed_target: 0.0,
            chamber_temp: None,
            ams_active_tray: None,
            last_error: None,
        }
    }
}

impl BambuState {
    pub fn apply_report_json(&mut self, payload: &[u8]) {
        let Ok(root) = serde_json::from_slice::<Value>(payload) else {
            return;
        };
        let Some(print) = root.get("print") else {
            return;
        };

        if let Some(s) = print.get("gcode_state").and_then(|v| v.as_str()) {
            self.gcode_state = s.to_string();
        }
        if let Some(s) = print.get("subtask_name").and_then(|v| v.as_str()) {
            if !s.is_empty() {
                self.subtask_name = s.to_string();
            }
        }
        if let Some(n) = print.get("mc_percent").and_then(|v| v.as_u64()) {
            self.mc_percent = n.min(100) as u8;
        }
        if let Some(n) = print.get("mc_remaining_time").and_then(|v| v.as_u64()) {
            self.remaining_minutes = n as u32;
        }
        if let Some(n) = print.get("layer_num").and_then(|v| v.as_u64()) {
            self.layer_num = n as u32;
        }
        if let Some(n) = print.get("total_layer_num").and_then(|v| v.as_u64()) {
            self.total_layer_num = n as u32;
        }
        if let Some(t) = print.get("nozzle_temper").and_then(|v| v.as_f64()) {
            self.nozzle_temp = t as f32;
        }
        if let Some(t) = print.get("nozzle_target_temper").and_then(|v| v.as_f64()) {
            self.nozzle_target = t as f32;
        }
        if let Some(t) = print.get("bed_temper").and_then(|v| v.as_f64()) {
            self.bed_temp = t as f32;
        }
        if let Some(t) = print.get("bed_target_temper").and_then(|v| v.as_f64()) {
            self.bed_target = t as f32;
        }
        if let Some(t) = print.get("chamber_temper").and_then(|v| v.as_f64()) {
            self.chamber_temp = Some(t as f32);
        }

        // H2D / X2D dual-extruder support: `print.device.extruder.info`
        if let Some(info_arr) = print
            .pointer("/device/extruder/info")
            .and_then(|v| v.as_array())
        {
            if let Some(second) = info_arr.get(1) {
                if let Some(t) = second.get("temp").and_then(|v| v.as_f64()) {
                    // Bambu packs target in upper 16 bits and actual in lower 16 bits on some firmwares
                    let temp_c = if t > 1000.0 {
                        (t as u32 & 0xFFFF) as f32
                    } else {
                        t as f32
                    };
                    self.nozzle_temp_2 = Some(temp_c);
                }
            }
        }

        if let Some(tray) = print.pointer("/ams/tray_now").and_then(|v| v.as_str()) {
            self.ams_active_tray = if tray == "255" || tray == "254" || tray.is_empty() {
                None
            } else {
                Some(format!("AMS #{tray}"))
            };
        }
    }

    pub fn format_remaining(&self) -> String {
        if self.remaining_minutes == 0 {
            return "--".to_string();
        }
        let h = self.remaining_minutes / 60;
        let m = self.remaining_minutes % 60;
        if h > 0 {
            format!("{h}h {m:02}m")
        } else {
            format!("{m}m")
        }
    }

    pub fn status_label(&self, lang: Language) -> String {
        let key = match self.gcode_state.as_str() {
            "RUNNING" => "bambu_status.running",
            "PAUSE" => "bambu_status.pause",
            "FINISH" => "bambu_status.finish",
            "PREPARE" => "bambu_status.prepare",
            "FAILED" => "bambu_status.failed",
            "UNCONFIGURED" => "bambu_status.unconfigured",
            "IDLE" => "bambu_status.idle",
            _ if !self.connected => "bambu_status.offline",
            _ => "bambu_status.idle",
        };
        i18n::t(lang, key)
    }
}

/// Custom certificate verifier that accepts Bambu Lab's self-signed local LAN certificate.
#[derive(Debug)]
struct LanSelfSignedVerifier;

impl ServerCertVerifier for LanSelfSignedVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::ED25519,
        ]
    }
}

/// Validate that a Bambu Lab target host is strictly on the local private LAN (RFC1918 / RFC4193 / loopback / .local).
/// Prevents sending printer credentials over unverified self-signed TLS to public internet hosts.
pub fn is_private_lan_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_private() || v4.is_loopback() || v4.is_link_local()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || ((v6.segments()[0] & 0xfe00) == 0xfc00) // ULA fc00::/7
                    || ((v6.segments()[0] & 0xffc0) == 0xfe80) // link-local fe80::/10
            }
        };
    }
    let lc = trimmed.to_ascii_lowercase();
    lc == "localhost"
        || (lc.ends_with(".local")
            && lc.len() > 6
            && lc
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'))
}

pub async fn run_bambu_loop(
    cfg: BambuConfig,
    tx: watch::Sender<BambuState>,
    mut stop_rx: watch::Receiver<bool>,
) {
    let mut state = BambuState {
        printer_name: cfg.printer_name.clone(),
        ..Default::default()
    };

    if !cfg.enabled || cfg.ip.trim().is_empty() || cfg.serial.trim().is_empty() || cfg.access_code.trim().is_empty() {
        state.connected = false;
        state.gcode_state = if cfg.enabled { "UNCONFIGURED".to_string() } else { "DISABLED".to_string() };
        let _ = tx.send(state);
        let _ = stop_rx.changed().await;
        return;
    }

    if !is_private_lan_host(&cfg.ip) {
        state.connected = false;
        state.gcode_state = "BLOCKED".to_string();
        state.last_error = Some(
            "Security block: Bambu LAN MQTT only allows private LAN IPs (10.x / 172.16-31.x / 192.168.x) or .local hosts.".to_string(),
        );
        let _ = tx.send(state);
        let _ = stop_rx.changed().await;
        return;
    }

    let report_topic = format!("device/{}/report", cfg.serial.trim());
    let request_topic = format!("device/{}/request", cfg.serial.trim());

    loop {
        if *stop_rx.borrow() {
            break;
        }

        let mut tls_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("rustls versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(LanSelfSignedVerifier))
        .with_no_client_auth();
        tls_cfg.enable_sni = false;

        let client_id = format!("miralite-{}", &cfg.serial.trim().chars().take(8).collect::<String>());
        let mut mqtt_opts = MqttOptions::new(client_id, cfg.ip.trim(), 8883);
        mqtt_opts.set_credentials("bblp", cfg.access_code.trim());
        mqtt_opts.set_keep_alive(Duration::from_secs(30));
        mqtt_opts.set_transport(Transport::Tls(TlsConfiguration::Rustls(Arc::new(tls_cfg))));

        let (client, mut eventloop) = AsyncClient::new(mqtt_opts, 32);
        let _ = client.subscribe(&report_topic, QoS::AtMostOnce).await;
        let _ = client
            .publish(
                &request_topic,
                QoS::AtMostOnce,
                false,
                br#"{"pushing":{"sequence_id":"0","command":"pushall"}}"#.to_vec(),
            )
            .await;

        loop {
            tokio::select! {
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        let _ = client.disconnect().await;
                        return;
                    }
                }
                ev = eventloop.poll() => {
                    match ev {
                        Ok(Event::Incoming(Packet::ConnAck(_))) => {
                            state.connected = true;
                            state.last_error = None;
                            if state.gcode_state == "OFFLINE" {
                                state.gcode_state = "IDLE".to_string();
                            }
                            let _ = tx.send(state.clone());
                            let _ = client
                                .publish(
                                    &request_topic,
                                    QoS::AtMostOnce,
                                    false,
                                    br#"{"pushing":{"sequence_id":"0","command":"pushall"}}"#.to_vec(),
                                )
                                .await;
                        }
                        Ok(Event::Incoming(Packet::Publish(p))) => {
                            state.connected = true;
                            state.last_error = None;
                            state.apply_report_json(&p.payload);
                            let _ = tx.send(state.clone());
                        }
                        Ok(_) => {}
                        Err(err) => {
                            state.connected = false;
                            state.last_error = Some(err.to_string());
                            let _ = tx.send(state.clone());
                            break;
                        }
                    }
                }
            }
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            _ = stop_rx.changed() => {
                if *stop_rx.borrow() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bambu_report_including_dual_extruder() {
        let json = br#"{
          "print": {
            "gcode_state": "RUNNING",
            "subtask_name": "Benchy_X2D.3mf",
            "mc_percent": 64,
            "mc_remaining_time": 47,
            "layer_num": 120,
            "total_layer_num": 240,
            "nozzle_temper": 220.5,
            "nozzle_target_temper": 220.0,
            "bed_temper": 55.2,
            "bed_target_temper": 55.0,
            "chamber_temper": 38.4,
            "ams": { "tray_now": "1" },
            "device": { "extruder": { "info": [{ "temp": 220 }, { "temp": 185 }] } }
          }
        }"#;

        let mut st = BambuState::default();
        st.apply_report_json(json);
        assert_eq!(st.gcode_state, "RUNNING");
        assert_eq!(st.subtask_name, "Benchy_X2D.3mf");
        assert_eq!(st.mc_percent, 64);
        assert_eq!(st.remaining_minutes, 47);
        assert_eq!(st.layer_num, 120);
        assert_eq!(st.total_layer_num, 240);
        assert!((st.nozzle_temp - 220.5).abs() < 0.1);
        assert_eq!(st.nozzle_temp_2, Some(185.0));
        assert_eq!(st.chamber_temp, Some(38.4));
        assert_eq!(st.ams_active_tray.as_deref(), Some("AMS #1"));
        assert_eq!(st.status_label(Language::En), "PRINTING");
        assert_eq!(st.status_label(Language::De), "DRUCKT");
        assert_eq!(st.format_remaining(), "47m");
    }

    #[test]
    fn enforces_private_lan_only_for_bambu_self_signed_tls() {
        assert!(is_private_lan_host("192.168.1.42"));
        assert!(is_private_lan_host("10.0.0.15"));
        assert!(is_private_lan_host("172.16.5.10"));
        assert!(is_private_lan_host("127.0.0.1"));
        assert!(is_private_lan_host("bambu-x2d.local"));
        assert!(!is_private_lan_host("8.8.8.8"));
        assert!(!is_private_lan_host("evil.example.com"));
        assert!(!is_private_lan_host(""));
    }
}
