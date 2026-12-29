use image::codecs::gif::GifDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, RgbaImage};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_SOURCE_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_GIF_MEMORY_BUDGET_BYTES: usize = 128 * 1024 * 1024;

pub struct BackgroundSource {
    loaded_path: Option<PathBuf>,
    loaded_size: (u32, u32),
    loaded_contain: bool,
    frames: Vec<(Arc<RgbaImage>, Duration)>,
    frame_index: usize,
    last_advance: Instant,
}

impl Default for BackgroundSource {
    fn default() -> Self {
        Self {
            loaded_path: None,
            loaded_size: (0, 0),
            loaded_contain: false,
            frames: Vec::new(),
            frame_index: 0,
            last_advance: Instant::now(),
        }
    }
}

impl BackgroundSource {
    pub fn ensure_loaded(&mut self, path: Option<&Path>, width: u32, height: u32) {
        self.ensure_loaded_with_fit(path, width, height, false);
    }

    pub fn ensure_loaded_with_fit(
        &mut self,
        path: Option<&Path>,
        width: u32,
        height: u32,
        contain: bool,
    ) {
        let target_path = path.map(|p| p.to_path_buf());
        if self.loaded_path == target_path
            && self.loaded_size == (width, height)
            && self.loaded_contain == contain
        {
            return;
        }
        self.loaded_path = target_path.clone();
        self.loaded_size = (width, height);
        self.loaded_contain = contain;
        self.frames.clear();
        self.frame_index = 0;
        self.last_advance = Instant::now();

        let Some(p) = target_path else { return };
        if !p.exists() || width == 0 || height == 0 {
            return;
        }
        if let Ok(meta) = std::fs::metadata(&p) {
            if meta.len() > MAX_SOURCE_IMAGE_BYTES {
                tracing::warn!("Skipping oversized image ({} bytes): {}", meta.len(), p.display());
                return;
            }
        }

        let bytes_per_frame = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4)
            .max(1);
        let max_gif_frames = (MAX_GIF_MEMORY_BUDGET_BYTES / bytes_per_frame).clamp(1, 120);

        let is_gif = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gif"))
            .unwrap_or(false);

        if is_gif {
            if let Ok(file) = File::open(&p) {
                if let Ok(decoder) = GifDecoder::new(BufReader::new(file)) {
                    if let Ok(frames) = decoder.into_frames().collect_frames() {
                        for f in frames.into_iter().take(max_gif_frames) {
                            let (num, den) = f.delay().numer_denom_ms();
                            let ms = if den == 0 { 100 } else { (num / den).max(33) };
                            let dyn_img = DynamicImage::ImageRgba8(f.into_buffer());
                            let rgba = if contain {
                                contain_resize(dyn_img, width, height)
                            } else {
                                cover_resize(dyn_img, width, height)
                            };
                            self.frames.push((Arc::new(rgba), Duration::from_millis(ms as u64)));
                        }
                    }
                }
            }
        } else if let Ok(img) = image::open(&p) {
            let rgba = if contain {
                contain_resize(img, width, height)
            } else {
                cover_resize(img, width, height)
            };
            self.frames.push((Arc::new(rgba), Duration::from_secs(3600)));
        }
    }

    pub fn current_frame(&mut self) -> Option<&RgbaImage> {
        self.advance_if_due();
        self.frames.get(self.frame_index).map(|(img, _)| img.as_ref())
    }

    pub fn current_frame_arc(&mut self) -> Option<Arc<RgbaImage>> {
        self.advance_if_due();
        self.frames.get(self.frame_index).map(|(img, _)| Arc::clone(img))
    }

    fn advance_if_due(&mut self) {
        if self.frames.len() > 1 {
            let delay = self.frames[self.frame_index].1;
            if self.last_advance.elapsed() >= delay {
                self.frame_index = (self.frame_index + 1) % self.frames.len();
                self.last_advance = Instant::now();
            }
        }
    }

    pub fn current_frame_index(&self) -> usize {
        self.frame_index
    }
}

/// Caches decoded static images and animated GIF frames for placed Image widgets.
#[derive(Default)]
pub struct WidgetImageStore {
    entries: HashMap<(PathBuf, u32, u32, bool), BackgroundSource>,
}

impl WidgetImageStore {
    pub fn resolve_frame(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        contain: bool,
        used_keys: &mut HashSet<(PathBuf, u32, u32, bool)>,
    ) -> Option<(Arc<RgbaImage>, usize)> {
        if width == 0 || height == 0 {
            return None;
        }
        let key = (path.to_path_buf(), width, height, contain);
        used_keys.insert(key.clone());
        let src = self.entries.entry(key).or_default();
        src.ensure_loaded_with_fit(Some(path), width, height, contain);
        let frame = src.current_frame_arc()?;
        Some((frame, src.current_frame_index()))
    }

    pub fn retain_only(&mut self, used_keys: &HashSet<(PathBuf, u32, u32, bool)>) {
        self.entries.retain(|k, _| used_keys.contains(k));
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

fn contain_resize(img: DynamicImage, tw: u32, th: u32) -> RgbaImage {
    let (sw, sh) = (img.width().max(1), img.height().max(1));
    let scale = (tw as f32 / sw as f32).min(th as f32 / sh as f32);
    let rw = ((sw as f32 * scale).round() as u32).clamp(1, tw);
    let rh = ((sh as f32 * scale).round() as u32).clamp(1, th);
    let resized = img.resize_exact(rw, rh, FilterType::Triangle).to_rgba8();

    let mut canvas = RgbaImage::from_pixel(tw, th, image::Rgba([6, 7, 9, 255]));
    let ox = (tw.saturating_sub(rw)) / 2;
    let oy = (th.saturating_sub(rh)) / 2;
    image::imageops::overlay(&mut canvas, &resized, ox as i64, oy as i64);
    canvas
}
