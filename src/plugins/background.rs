use image::codecs::gif::GifDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, RgbaImage};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct BackgroundSource {
    loaded_path: Option<PathBuf>,
    loaded_size: (u32, u32),
    frames: Vec<(RgbaImage, Duration)>,
    frame_index: usize,
    last_advance: Instant,
}

impl Default for BackgroundSource {
    fn default() -> Self {
        Self {
            loaded_path: None,
            loaded_size: (0, 0),
            frames: Vec::new(),
            frame_index: 0,
            last_advance: Instant::now(),
        }
    }
}

impl BackgroundSource {
    pub fn ensure_loaded(&mut self, path: Option<&Path>, width: u32, height: u32) {
        let target_path = path.map(|p| p.to_path_buf());
        if self.loaded_path == target_path && self.loaded_size == (width, height) {
            return;
        }
        self.loaded_path = target_path.clone();
        self.loaded_size = (width, height);
        self.frames.clear();
        self.frame_index = 0;
        self.last_advance = Instant::now();

        let Some(p) = target_path else { return };
        if !p.exists() {
            return;
        }

        let is_gif = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gif"))
            .unwrap_or(false);

        if is_gif {
            if let Ok(file) = File::open(&p) {
                if let Ok(decoder) = GifDecoder::new(BufReader::new(file)) {
                    if let Ok(frames) = decoder.into_frames().collect_frames() {
                        for f in frames.into_iter().take(120) {
                            let (num, den) = f.delay().numer_denom_ms();
                            let ms = if den == 0 { 100 } else { (num / den).max(33) };
                            let rgba = cover_resize(DynamicImage::ImageRgba8(f.into_buffer()), width, height);
                            self.frames.push((rgba, Duration::from_millis(ms as u64)));
                        }
                    }
                }
            }
        } else if let Ok(img) = image::open(&p) {
            self.frames
                .push((cover_resize(img, width, height), Duration::from_secs(3600)));
        }
    }

    pub fn current_frame(&mut self) -> Option<&RgbaImage> {
        if self.frames.is_empty() {
            return None;
        }
        if self.frames.len() > 1 {
            let delay = self.frames[self.frame_index].1;
            if self.last_advance.elapsed() >= delay {
                self.frame_index = (self.frame_index + 1) % self.frames.len();
                self.last_advance = Instant::now();
            }
        }
        Some(&self.frames[self.frame_index].0)
    }
}

fn cover_resize(img: DynamicImage, tw: u32, th: u32) -> RgbaImage {
    let (sw, sh) = (img.width().max(1), img.height().max(1));
    let scale = (tw as f32 / sw as f32).max(th as f32 / sh as f32);
    let rw = (sw as f32 * scale).ceil() as u32;
    let rh = (sh as f32 * scale).ceil() as u32;
    let resized = img.resize_exact(rw.max(tw), rh.max(th), FilterType::Triangle);
    let x = (resized.width().saturating_sub(tw)) / 2;
    let y = (resized.height().saturating_sub(th)) / 2;
    resized.crop_imm(x, y, tw, th).to_rgba8()
}
