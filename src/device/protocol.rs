//! Wire-level USB HID packet builders for the Mirabox D69 (`VID=0x2100`, `PID=0x0027`).
//!
//! All output reports are 1025 bytes: 1-byte Report ID (`0x00`) followed by a
//! 1024-byte zero-padded payload. See `PROTOCOL.md` for reverse-engineering notes.

pub const DEFAULT_VID: u16 = 0x2100;
pub const DEFAULT_PID: u16 = 0x0027;
pub const USAGE_PAGE_VENDOR: u16 = 0xFFA0;
pub const USAGE_VENDOR: u16 = 0x0001;

pub const NATIVE_WIDTH: u32 = 480;
pub const NATIVE_HEIGHT: u32 = 1280;

/// Target/key ID used by `D69DeviceOperation::sendExtendedFrame` (`ImageStruct+0x2C = 0xB1`).
pub const D69_SCREEN_TARGET_ID: u8 = 0xB1;

pub const REPORT_ID: u8 = 0x00;
pub const PAYLOAD_LEN: usize = 1024;
pub const REPORT_LEN: usize = PAYLOAD_LEN + 1;

fn new_report() -> Vec<u8> {
    vec![0u8; REPORT_LEN]
}

fn write_crt_verb(buf: &mut [u8], verb: &[u8]) {
    buf[0] = REPORT_ID;
    buf[1] = b'C';
    buf[2] = b'R';
    buf[3] = b'T';
    buf[4] = 0x00;
    buf[5] = 0x00;
    let end = 6 + verb.len();
    buf[6..end].copy_from_slice(verb);
}

/// Wake the display panel (`CRT\0\0DIS\0\0\x01`).
pub fn build_wake() -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"DIS");
    r[11] = 0x01;
    r
}

/// Put the display panel to sleep (`CRT\0\0HAN\0\0\x01`).
pub fn build_sleep() -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"HAN");
    r[11] = 0x01;
    r
}

/// Set backlight brightness in percent (`0..=100`, `CRT\0\0LIG\0\0<pct>`).
pub fn build_brightness(pct: u8) -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"LIG");
    r[11] = pct.min(100);
    r
}

/// Clear all screen content (`CRT\0\0CLE\0\0\0\xFF`).
pub fn build_clear() -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"CLE");
    r[12] = 0xFF;
    r
}

/// Commit/flush staged image data to the screen (`CRT\0\0STP`).
pub fn build_commit() -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"STP");
    r
}

/// Legacy/init handshake packet (`\x00HAN`).
pub fn build_handshake() -> Vec<u8> {
    let mut r = new_report();
    r[0] = REPORT_ID;
    r[1] = b'H';
    r[2] = b'A';
    r[3] = b'N';
    r
}

/// Keepalive heartbeat packet (`CRT\0\0CONNECT`).
pub fn build_heartbeat() -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"CONNECT");
    r
}

/// Switch device operating mode (`CRT\0\0MOD\0\0<mode>`).
pub fn build_mode_change(mode: u8) -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"MOD");
    r[11] = mode;
    r
}

/// Set D69 device status (`CRT\0\0SET\0\0\0<status>` from `D69DeviceOperation::sendDeviceStatus`).
pub fn build_set_status(status: u8) -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"SET");
    r[12] = status;
    r
}

/// Switch D69 extended screen mode (`CRT\0\0SCREEN\x01` = PC live frames, `\x00` = onboard clock).
pub fn build_screen_mode(extended: bool) -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"SCREEN");
    r[12] = u8::from(extended);
    r
}

/// Software reset / init command (`CRT\0\0INIT\0\0`).
pub fn build_init_reset() -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"INIT");
    r
}

/// Build the 32-byte `DRA` header matching `SDDevice::getSecondaryScreenPicInfo`.
///
/// Prepended directly in front of the JPEG bytes before splitting the combined
/// stream into 1024-byte HID payload chunks (`total_len = jpeg_len + 32`):
/// - `[0..3]`   = `"CRT"`
/// - `[3..5]`   = `0x00, 0x00`
/// - `[5..8]`   = `"DRA"`
/// - `[8..12]`  = `total_len` (32-bit big-endian, includes the 32 header bytes)
/// - `[12]`     = target ID (`0xB1` for D69 fullscreen)
/// - `[13..15]` = `width` (16-bit big-endian)
/// - `[15..17]` = `height` (16-bit big-endian)
/// - `[17..19]` = `x` (16-bit big-endian)
/// - `[19..21]` = `y` (16-bit big-endian)
/// - `[21..32]` = `0x00` padding
pub fn build_draw_header(
    jpeg_len: usize,
    target_id: u8,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
) -> [u8; 32] {
    let mut h = [0u8; 32];
    h[0] = b'C';
    h[1] = b'R';
    h[2] = b'T';
    h[3] = 0x00;
    h[4] = 0x00;
    h[5] = b'D';
    h[6] = b'R';
    h[7] = b'A';
    let total_len = (jpeg_len + 32) as u32;
    h[8..12].copy_from_slice(&total_len.to_be_bytes());
    h[12] = target_id;
    h[13..15].copy_from_slice(&width.to_be_bytes());
    h[15..17].copy_from_slice(&height.to_be_bytes());
    h[17..19].copy_from_slice(&x.to_be_bytes());
    h[19..21].copy_from_slice(&y.to_be_bytes());
    h
}

/// Build image packets without appending `CRT\0\0STP`.
pub fn build_image_packets_no_commit(
    jpeg_bytes: &[u8],
    target_id: u8,
    width: u16,
    height: u16,
) -> Vec<Vec<u8>> {
    let header = build_draw_header(jpeg_bytes.len(), target_id, 0, 0, width, height);
    let mut stream = Vec::with_capacity(header.len() + jpeg_bytes.len());
    stream.extend_from_slice(&header);
    stream.extend_from_slice(jpeg_bytes);

    let mut packets = Vec::with_capacity((stream.len() / PAYLOAD_LEN) + 1);
    for chunk in stream.chunks(PAYLOAD_LEN) {
        let mut r = new_report();
        r[0] = REPORT_ID;
        r[1..1 + chunk.len()].copy_from_slice(chunk);
        packets.push(r);
    }
    packets
}

/// Build the full sequence of 1025-byte HID output reports to render a JPEG frame
/// onto the D69 secondary screen:
/// 1. Concatenate `[32-byte DRA header || jpeg_bytes]` into one stream.
/// 2. Split into 1024-byte chunks, each prefixed with Report ID `0x00`.
/// 3. Append a `CRT\0\0STP` commit packet.
pub fn build_image_packets(jpeg_bytes: &[u8], width: u16, height: u16) -> Vec<Vec<u8>> {
    let mut packets = build_image_packets_no_commit(jpeg_bytes, D69_SCREEN_TARGET_ID, width, height);
    packets.push(build_commit());
    packets
}

/// Build `M_V` image packets matching `SDDevice::getSecondaryScreenPicInfo` (`type == 0x12`):
/// 1024-byte header starting with `"M_V"`, `[8..12] = (jpeg_len + 32) BE`, `[12] = target_id`,
/// `[13..21] = (width, height, 0, 0) BE`, followed by 1024-byte JPEG payload chunks.
pub fn build_mv_packets(
    jpeg_bytes: &[u8],
    target_id: u8,
    width: u16,
    height: u16,
) -> Vec<Vec<u8>> {
    let mut hdr = new_report();
    hdr[0] = REPORT_ID;
    hdr[1] = b'M';
    hdr[2] = b'_';
    hdr[3] = b'V';
    let total_len = (jpeg_bytes.len() + 32) as u32;
    hdr[9..13].copy_from_slice(&total_len.to_be_bytes());
    hdr[13] = target_id;
    hdr[14..16].copy_from_slice(&width.to_be_bytes());
    hdr[16..18].copy_from_slice(&height.to_be_bytes());

    let mut packets = Vec::with_capacity((jpeg_bytes.len() / PAYLOAD_LEN) + 2);
    packets.push(hdr);
    for chunk in jpeg_bytes.chunks(PAYLOAD_LEN) {
        let mut r = new_report();
        r[0] = REPORT_ID;
        r[1..1 + chunk.len()].copy_from_slice(chunk);
        packets.push(r);
    }
    packets
}

/// Build `CRT\0\0LOG` logo/image packets matching `SDDevice::sendLogoSizeCommand`:
/// header `[0]=0x00, [1..4]="CRT", [6..9]="LOG", [9..13]=jpeg_len BE, [13]=idx`,
/// followed by 1024-byte JPEG chunks and `CRT\0\0STP`.
pub fn build_log_packets(jpeg_bytes: &[u8], idx: u8) -> Vec<Vec<u8>> {
    let mut hdr = new_report();
    write_crt_verb(&mut hdr, b"LOG");
    let sz = jpeg_bytes.len() as u32;
    hdr[9..13].copy_from_slice(&sz.to_be_bytes());
    hdr[13] = idx;

    let mut packets = Vec::with_capacity((jpeg_bytes.len() / PAYLOAD_LEN) + 3);
    packets.push(hdr);
    for chunk in jpeg_bytes.chunks(PAYLOAD_LEN) {
        let mut r = new_report();
        r[0] = REPORT_ID;
        r[1..1 + chunk.len()].copy_from_slice(chunk);
        packets.push(r);
    }
    packets.push(build_commit());
    packets
}

/// Build a simple `CRT\0\0TIM` time-sync packet for the onboard clock.
///
/// Includes year (u16 BE), month, day, hour, minute, second, weekday (Mon=1..Sun=7).
pub fn build_time_sync(
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    weekday: u8,
) -> Vec<u8> {
    let mut r = new_report();
    write_crt_verb(&mut r, b"TIM");
    r[10..12].copy_from_slice(&year.to_be_bytes());
    r[12] = month;
    r[13] = day;
    r[14] = hour;
    r[15] = minute;
    r[16] = second;
    r[17] = weekday;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_packet_matches_spec() {
        let p = build_wake();
        assert_eq!(p.len(), REPORT_LEN);
        assert_eq!(&p[0..12], b"\x00CRT\x00\x00DIS\x00\x00\x01");
    }

    #[test]
    fn sleep_packet_matches_spec() {
        let p = build_sleep();
        assert_eq!(p.len(), REPORT_LEN);
        assert_eq!(&p[0..12], b"\x00CRT\x00\x00HAN\x00\x00\x01");
    }

    #[test]
    fn brightness_is_clamped_to_100() {
        let p = build_brightness(150);
        assert_eq!(&p[0..9], b"\x00CRT\x00\x00LIG");
        assert_eq!(p[11], 100);
    }

    #[test]
    fn clear_and_commit_packets() {
        let c = build_clear();
        assert_eq!(&c[0..9], b"\x00CRT\x00\x00CLE");
        assert_eq!(c[12], 0xFF);
        let s = build_commit();
        assert_eq!(&s[0..9], b"\x00CRT\x00\x00STP");
    }

    #[test]
    fn mode_change_packet_matches_spec() {
        let p = build_mode_change(0x01);
        assert_eq!(p.len(), REPORT_LEN);
        assert_eq!(&p[0..12], b"\x00CRT\x00\x00MOD\x00\x00\x01");
    }

    #[test]
    fn set_status_packet_matches_spec() {
        let p = build_set_status(0x01);
        assert_eq!(p.len(), REPORT_LEN);
        assert_eq!(&p[0..13], b"\x00CRT\x00\x00SET\x00\x00\x00\x01");
    }

    #[test]
    fn screen_mode_packet_matches_spec() {
        let on = build_screen_mode(true);
        assert_eq!(on.len(), REPORT_LEN);
        assert_eq!(&on[0..13], b"\x00CRT\x00\x00SCREEN\x01");
        let off = build_screen_mode(false);
        assert_eq!(off.len(), REPORT_LEN);
        assert_eq!(&off[0..13], b"\x00CRT\x00\x00SCREEN\x00");
        let rst = build_init_reset();
        assert_eq!(rst.len(), REPORT_LEN);
        assert_eq!(&rst[0..12], b"\x00CRT\x00\x00INIT\x00\x00");
    }

    #[test]
    fn draw_header_encodes_total_len_and_geometry_be() {
        let h = build_draw_header(0x01_00_00, D69_SCREEN_TARGET_ID, 10, 20, 480, 1280);
        assert_eq!(h.len(), 32);
        assert_eq!(&h[0..8], b"CRT\x00\x00DRA");
        assert_eq!(&h[8..12], &(0x01_00_00u32 + 32).to_be_bytes());
        assert_eq!(h[12], D69_SCREEN_TARGET_ID);
        assert_eq!(&h[13..15], &480u16.to_be_bytes());
        assert_eq!(&h[15..17], &1280u16.to_be_bytes());
        assert_eq!(&h[17..19], &10u16.to_be_bytes());
        assert_eq!(&h[19..21], &20u16.to_be_bytes());
        assert_eq!(&h[21..32], &[0u8; 11]);
    }

    #[test]
    fn mv_and_log_packets_match_spec() {
        let data = vec![0xCDu8; PAYLOAD_LEN + 5];
        let mv = build_mv_packets(&data, D69_SCREEN_TARGET_ID, 480, 1280);
        assert_eq!(mv.len(), 3); // header + 2 chunks
        assert_eq!(&mv[0][0..4], b"\x00M_V");
        assert_eq!(&mv[0][9..13], &(data.len() as u32 + 32).to_be_bytes());
        assert_eq!(mv[0][13], D69_SCREEN_TARGET_ID);
        assert_eq!(&mv[0][14..16], &480u16.to_be_bytes());
        assert_eq!(&mv[0][16..18], &1280u16.to_be_bytes());
        assert_eq!(mv[1][1], 0xCD);
        assert_eq!(mv[2][5], 0xCD);
        assert_eq!(mv[2][6], 0x00);

        let log = build_log_packets(&data, 0);
        assert_eq!(log.len(), 4); // header + 2 chunks + STP
        assert_eq!(&log[0][0..9], b"\x00CRT\x00\x00LOG");
        assert_eq!(&log[0][9..13], &(data.len() as u32).to_be_bytes());
        assert_eq!(log[0][13], 0);
        assert_eq!(&log[3][6..9], b"STP");
    }

    #[test]
    fn image_packets_prepend_header_then_chunk_and_append_commit() {
        let data = vec![0xABu8; PAYLOAD_LEN];
        let pkts = build_image_packets(&data, 480, 1280);
        // 32 header + 1024 data = 1056 bytes -> 2 chunk packets + 1 commit packet
        assert_eq!(pkts.len(), 3);
        assert_eq!(pkts[0][0], 0x00);
        assert_eq!(&pkts[0][1..9], b"CRT\x00\x00DRA");
        assert_eq!(pkts[0][13], D69_SCREEN_TARGET_ID);
        assert_eq!(pkts[0][33], 0xAB); // first JPEG byte right after 32-byte header
        assert_eq!(pkts[0][1024], 0xAB);
        assert_eq!(pkts[1][0], 0x00);
        assert_eq!(pkts[1][32], 0xAB); // remaining 32 bytes in second chunk
        assert_eq!(pkts[1][33], 0x00);
        assert_eq!(&pkts[2][6..9], b"STP");
    }
}
