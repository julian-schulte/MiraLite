//! Zero-dependency local HTTP / MJPEG live display server for browsers, tablets & phones.
//!
//! Security defaults:
//! - Binds to `127.0.0.1:<port>` by default; `0.0.0.0:<port>` requires explicit user opt-in.
//! - Caps request headers at 4 KiB with a 2-second read timeout.
//! - Allows at most 8 simultaneous MJPEG streaming viewers.
//! - Serves only fixed read-only endpoints (`/`, `/stream.mjpeg`, `/frame.jpg`, `/health`).

use crate::config::AppConfig;
use crate::device::display::DisplayModel;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};

const MAX_HTTP_REQ_BYTES: usize = 4096;
const MAX_CONCURRENT_VIEWERS: usize = 8;
const MAX_TOTAL_CONNECTIONS: usize = 24;
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MJPEG_BOUNDARY: &str = "miraliteframe";

#[derive(Debug, Clone, Default)]
pub struct WebServerStatus {
    pub running: bool,
    pub bind_addr: String,
    pub local_url: String,
    pub lan_url: Option<String>,
    pub viewers: usize,
    pub last_error: Option<String>,
}

const VIEWER_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<meta name="apple-mobile-web-app-capable" content="yes">
<meta name="apple-mobile-web-app-status-bar-style" content="black">
<title>MiraLite Display</title>
<style>
  html,body{margin:0;padding:0;width:100%;height:100%;background:#000;overflow:hidden;user-select:none;font-family:system-ui,-apple-system,sans-serif;}
  #wrap{position:fixed;inset:0;display:flex;align-items:center;justify-content:center;background:#000;}
  #feed{width:100%;height:100%;object-fit:contain;display:block;image-rendering:auto;}
  #hint{position:fixed;right:14px;bottom:14px;padding:6px 12px;border-radius:999px;background:rgba(16,18,20,.72);border:1px solid rgba(255,255,255,.14);color:#c4cac4;font-size:12px;opacity:0;transition:opacity .25s;cursor:pointer;}
  body:hover #hint{opacity:1;}
</style>
</head>
<body>
<div id="wrap"><img id="feed" src="/stream.mjpeg" alt="MiraLite Live Display"></div>
<button id="hint" type="button">Fullscreen</button>
<script>
const img=document.getElementById('feed'),btn=document.getElementById('hint');
function toggleFs(){if(!document.fullscreenElement){document.documentElement.requestFullscreen?.().catch(()=>{});}else{document.exitFullscreen?.().catch(()=>{});}}
btn.addEventListener('click',toggleFs);
img.addEventListener('dblclick',toggleFs);
img.addEventListener('error',()=>{setTimeout(()=>{img.src='/stream.mjpeg?t='+Date.now();},1500);});
</script>
</body>
</html>"#;

/// Detect the machine's primary local LAN IPv4 address without sending any packets on the wire.
pub fn detect_lan_ipv4() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip.to_string()),
        _ => None,
    }
}

pub fn spawn_web_display_task(
    mut cfg_rx: watch::Receiver<AppConfig>,
    frame_rx: watch::Receiver<Arc<Vec<u8>>>,
    status: Arc<Mutex<WebServerStatus>>,
) {
    tokio::spawn(async move {
        let active_viewers = Arc::new(AtomicUsize::new(0));
        let conn_limit = Arc::new(Semaphore::new(MAX_TOTAL_CONNECTIONS));
        loop {
            let cfg = cfg_rx.borrow().clone();
            if cfg.device.model != DisplayModel::WebDisplay {
                if let Ok(mut st) = status.lock() {
                    st.running = false;
                    st.viewers = 0;
                    st.last_error = None;
                }
                if cfg_rx.changed().await.is_err() {
                    break;
                }
                continue;
            }

            let port = cfg.device.web_port.max(1024);
            let allow_lan = cfg.device.web_allow_lan;
            let host = if allow_lan { "0.0.0.0" } else { "127.0.0.1" };
            let bind_str = format!("{host}:{port}");
            let bind_addr: SocketAddr = match bind_str.parse() {
                Ok(a) => a,
                Err(e) => {
                    if let Ok(mut st) = status.lock() {
                        st.running = false;
                        st.last_error = Some(e.to_string());
                    }
                    let _ = cfg_rx.changed().await;
                    continue;
                }
            };

            let listener = match TcpListener::bind(bind_addr).await {
                Ok(l) => l,
                Err(e) => {
                    if let Ok(mut st) = status.lock() {
                        st.running = false;
                        st.bind_addr = bind_str.clone();
                        st.last_error = Some(format!("Port {port}: {e}"));
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                        res = cfg_rx.changed() => { if res.is_err() { break; } }
                    }
                    continue;
                }
            };

            let local_url = format!("http://127.0.0.1:{port}");
            let lan_url = if allow_lan {
                detect_lan_ipv4().map(|ip| format!("http://{ip}:{port}"))
            } else {
                None
            };
            if let Ok(mut st) = status.lock() {
                st.running = true;
                st.bind_addr = bind_str;
                st.local_url = local_url;
                st.lan_url = lan_url;
                st.last_error = None;
            }
            tracing::info!("MiraLite Web Display listening on {bind_addr}");

            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _peer)) => {
                                let Ok(permit) = Arc::clone(&conn_limit).try_acquire_owned() else {
                                    drop(stream);
                                    continue;
                                };
                                let rx = frame_rx.clone();
                                let viewers = Arc::clone(&active_viewers);
                                let st_ref = Arc::clone(&status);
                                tokio::spawn(async move {
                                    let _permit = permit;
                                    handle_connection(stream, rx, viewers, st_ref).await;
                                });
                            }
                            Err(e) => {
                                tracing::warn!("Web display accept error: {e}");
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        }
                    }
                    changed = cfg_rx.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        let next = cfg_rx.borrow().clone();
                        if next.device.model != DisplayModel::WebDisplay
                            || next.device.web_port.max(1024) != port
                            || next.device.web_allow_lan != allow_lan
                        {
                            break;
                        }
                    }
                }
            }
        }
    });
}

/// Parse the HTTP request target path from the first request line (`GET /path HTTP/1.1`).
pub fn parse_get_path(req_bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(req_bytes).ok()?;
    let first_line = text.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?;
    if method != "GET" {
        return None;
    }
    let raw_target = parts.next()?;
    Some(raw_target.split('?').next().unwrap_or(raw_target))
}

async fn write_bounded(stream: &mut TcpStream, data: &[u8]) -> bool {
    matches!(
        tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(data)).await,
        Ok(Ok(()))
    )
}

async fn flush_bounded(stream: &mut TcpStream) -> bool {
    matches!(
        tokio::time::timeout(WRITE_TIMEOUT, stream.flush()).await,
        Ok(Ok(()))
    )
}

async fn handle_connection(
    mut stream: TcpStream,
    mut frame_rx: watch::Receiver<Arc<Vec<u8>>>,
    viewers: Arc<AtomicUsize>,
    status: Arc<Mutex<WebServerStatus>>,
) {
    let _ = stream.set_nodelay(true);
    let mut buf = vec![0u8; MAX_HTTP_REQ_BYTES];
    let n = match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => n,
        _ => return,
    };

    let Some(path) = parse_get_path(&buf[..n]) else {
        let _ = write_bounded(
            &mut stream,
            b"HTTP/1.1 405 Method Not Allowed\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        )
        .await;
        return;
    };

    match path {
        "/" | "/index.html" => {
            let body = VIEWER_HTML.as_bytes();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
                body.len()
            );
            if write_bounded(&mut stream, header.as_bytes()).await {
                let _ = write_bounded(&mut stream, body).await;
            }
        }
        "/health" => {
            let body = b"{\"ok\":true}";
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
                body.len()
            );
            if write_bounded(&mut stream, header.as_bytes()).await {
                let _ = write_bounded(&mut stream, body).await;
            }
        }
        "/frame.jpg" => {
            let jpg = frame_rx.borrow().clone();
            if jpg.is_empty() {
                let _ = write_bounded(
                    &mut stream,
                    b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
                )
                .await;
                return;
            }
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
                jpg.len()
            );
            if write_bounded(&mut stream, header.as_bytes()).await {
                let _ = write_bounded(&mut stream, &jpg).await;
            }
        }
        "/stream.mjpeg" => {
            let prev = viewers.fetch_add(1, Ordering::SeqCst);
            if prev >= MAX_CONCURRENT_VIEWERS {
                viewers.fetch_sub(1, Ordering::SeqCst);
                let _ = write_bounded(
                    &mut stream,
                    b"HTTP/1.1 429 Too Many Requests\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
                )
                .await;
                return;
            }
            if let Ok(mut st) = status.lock() {
                st.viewers = viewers.load(Ordering::Relaxed);
            }

            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary={MJPEG_BOUNDARY}\r\nCache-Control: no-store, no-cache\r\nPragma: no-cache\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n--{MJPEG_BOUNDARY}\r\n"
            );
            if write_bounded(&mut stream, hdr.as_bytes()).await {
                let tail = format!("\r\n--{MJPEG_BOUNDARY}\r\n");
                loop {
                    let jpg = frame_rx.borrow_and_update().clone();
                    if !jpg.is_empty() {
                        // Trailing boundary after each JPEG forces Chrome to paint immediately without 1-frame lag
                        let part = format!(
                            "Content-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                            jpg.len()
                        );
                        if !write_bounded(&mut stream, part.as_bytes()).await
                            || !write_bounded(&mut stream, &jpg).await
                            || !write_bounded(&mut stream, tail.as_bytes()).await
                            || !flush_bounded(&mut stream).await
                        {
                            break;
                        }
                    }
                    tokio::select! {
                        res = frame_rx.changed() => {
                            if res.is_err() {
                                break;
                            }
                        }
                        _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                    }
                }
            }

            let left = viewers.fetch_sub(1, Ordering::SeqCst).saturating_sub(1);
            if let Ok(mut st) = status.lock() {
                st.viewers = left;
            }
        }
        _ => {
            let _ = write_bounded(
                &mut stream,
                b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            )
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_get_paths_and_rejects_other_methods() {
        assert_eq!(parse_get_path(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n"), Some("/"));
        assert_eq!(
            parse_get_path(b"GET /stream.mjpeg?t=123 HTTP/1.1\r\n\r\n"),
            Some("/stream.mjpeg")
        );
        assert_eq!(parse_get_path(b"POST / HTTP/1.1\r\n\r\n"), None);
        assert_eq!(parse_get_path(b""), None);
    }
}
