use crate::platform::{PlatformError, Rect, WindowInfo};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const OCR_CACHE_TTL_MS: u64 = 1200;
pub const DEFAULT_MIN_TEXT_HEIGHT: f32 = 0.012;

/// Normalized bounding box in Apple Vision coordinate space:
/// `x` in `[0..1]` from left, `y` in `[0..1]` from **bottom**.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct NormalizedVisionBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl NormalizedVisionBox {
    /// Converts Vision's bottom-left normalized `[0..1]` box into macOS logical screen points
    /// (top-left origin) relative to `window_bounds`.
    ///
    /// Because Vision coordinates are normalized to the captured image dimensions and
    /// `screencapture -o -l <wid>` captures the shadowless window frame matching `window_bounds`,
    /// Retina backing scale factors cancel out cleanly.
    pub fn to_screen_rect(&self, window_bounds: Rect) -> Rect {
        let nx = self.x.clamp(0.0, 1.0);
        let ny = self.y.clamp(0.0, 1.0);
        let nw = self.width.clamp(0.0, 1.0 - nx);
        let nh = self.height.clamp(0.0, 1.0 - ny);
        Rect {
            x: window_bounds.x + nx * window_bounds.width,
            y: window_bounds.y + (1.0 - ny - nh) * window_bounds.height,
            width: (nw * window_bounds.width).max(1.0),
            height: (nh * window_bounds.height).max(1.0),
        }
    }

    pub fn union(&self, other: &Self) -> Self {
        let min_x = self.x.min(other.x);
        let min_y = self.y.min(other.y);
        let max_x = (self.x + self.width).max(other.x + other.width);
        let max_y = (self.y + self.height).max(other.y + other.height);
        Self {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0.0),
            height: (max_y - min_y).max(0.0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OcrCharBox {
    pub byte_start: usize,
    pub byte_end: usize,
    pub bbox: NormalizedVisionBox,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OcrObservation {
    pub text: String,
    pub confidence: f32,
    pub bbox: NormalizedVisionBox,
    #[serde(default)]
    pub chars: Vec<OcrCharBox>,
}

impl OcrObservation {
    /// Computes the exact Vision sub-box for a UTF-8 byte range `[byte_start, byte_end)`
    /// inside `self.text` using per-character `VNRecognizedText.boundingBox(for:)` boxes.
    /// Falls back to proportional horizontal interpolation only if `chars` is empty.
    pub fn sub_box_for_byte_range(
        &self,
        byte_start: usize,
        byte_end: usize,
    ) -> NormalizedVisionBox {
        if byte_start >= byte_end || byte_start >= self.text.len() {
            return self.bbox;
        }
        let clamped_end = byte_end.min(self.text.len());
        let mut acc: Option<NormalizedVisionBox> = None;
        for ch in &self.chars {
            if ch.byte_end > byte_start && ch.byte_start < clamped_end {
                acc = Some(match acc {
                    Some(prev) => prev.union(&ch.bbox),
                    None => ch.bbox,
                });
            }
        }
        if let Some(exact) = acc {
            return exact;
        }

        // Fallback proportional horizontal split when synthetic test observations omit `chars`
        let total_chars = self.text.chars().count().max(1) as f64;
        let prefix_chars = self.text[..byte_start].chars().count() as f64;
        let span_chars = self.text[byte_start..clamped_end].chars().count().max(1) as f64;
        let frac_start = (prefix_chars / total_chars).clamp(0.0, 1.0);
        let frac_width = (span_chars / total_chars).clamp(0.0, 1.0 - frac_start);
        NormalizedVisionBox {
            x: self.bbox.x + self.bbox.width * frac_start,
            y: self.bbox.y,
            width: self.bbox.width * frac_width,
            height: self.bbox.height,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OcrMatch {
    pub matched_text: String,
    pub full_text: String,
    pub confidence: f32,
    pub bounds: Rect,
    pub center_x: f64,
    pub center_y: f64,
    pub score: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OcrCacheKey {
    pub window_id: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl OcrCacheKey {
    pub fn from_window(window: &WindowInfo) -> Self {
        Self {
            window_id: window.window_id,
            x: window.bounds.x.round() as i32,
            y: window.bounds.y.round() as i32,
            width: window.bounds.width.round() as i32,
            height: window.bounds.height.round() as i32,
        }
    }
}

#[derive(Debug, Default)]
pub struct OcrWindowCache {
    entries: HashMap<OcrCacheKey, (Instant, Vec<OcrObservation>)>,
}

impl OcrWindowCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &OcrCacheKey) -> Option<Vec<OcrObservation>> {
        let (ts, obs) = self.entries.get(key)?;
        if ts.elapsed() < Duration::from_millis(OCR_CACHE_TTL_MS) {
            Some(obs.clone())
        } else {
            None
        }
    }

    pub fn insert(&mut self, key: OcrCacheKey, observations: Vec<OcrObservation>) {
        // Evict stale entries opportunistically to keep cache tiny.
        self.entries
            .retain(|_, (ts, _)| ts.elapsed() < Duration::from_millis(OCR_CACHE_TTL_MS));
        self.entries.insert(key, (Instant::now(), observations));
    }

    pub fn invalidate_window(&mut self, window_id: u32) {
        self.entries.retain(|k, _| k.window_id != window_id);
    }

    pub fn invalidate_all(&mut self) {
        self.entries.clear();
    }
}

/// Finds case-insensitive substring byte ranges `(orig_start, orig_end)` in `haystack`
/// for `needle`, supporting both direct matching and whitespace-collapsed matching
/// (e.g. query `"作品 18"` matching Vision's `"作品18推荐"`).
fn find_substring_ranges(haystack: &str, needle: &str) -> Vec<(usize, usize, bool)> {
    let needle_trimmed = needle.trim();
    if haystack.is_empty() || needle_trimmed.is_empty() {
        return Vec::new();
    }

    // Build a lowered character stream where every lowered char maps back to its original
    // UTF-8 byte range `(orig_byte_start, orig_byte_end)` in `haystack`.
    let mut lowered_chars: Vec<(char, usize, usize)> = Vec::with_capacity(haystack.len());
    for (byte_idx, ch) in haystack.char_indices() {
        let byte_end = byte_idx + ch.len_utf8();
        for lc in ch.to_lowercase() {
            lowered_chars.push((lc, byte_idx, byte_end));
        }
    }

    let needle_chars: Vec<char> = needle_trimmed
        .chars()
        .flat_map(char::to_lowercase)
        .collect();
    if needle_chars.is_empty() {
        return Vec::new();
    }

    let mut ranges: Vec<(usize, usize, bool)> = Vec::new();
    if needle_chars.len() <= lowered_chars.len() {
        let mut i = 0usize;
        while i + needle_chars.len() <= lowered_chars.len() {
            let matched =
                (0..needle_chars.len()).all(|j| lowered_chars[i + j].0 == needle_chars[j]);
            if matched {
                let start_b = lowered_chars[i].1;
                let end_b = lowered_chars[i + needle_chars.len() - 1].2;
                ranges.push((start_b, end_b, false));
                i += needle_chars.len();
            } else {
                i += 1;
            }
        }
    }

    if !ranges.is_empty() {
        return ranges;
    }

    // Whitespace-collapsed fallback (crucial for CJK tabs where Vision omits spaces, e.g. "作品18推荐")
    let compact_hay: Vec<(char, usize, usize)> = lowered_chars
        .into_iter()
        .filter(|(c, _, _)| !c.is_whitespace())
        .collect();
    let compact_needle: Vec<char> = needle_chars
        .into_iter()
        .filter(|c| !c.is_whitespace())
        .collect();
    if !compact_needle.is_empty() && compact_needle.len() <= compact_hay.len() {
        let mut i = 0usize;
        while i + compact_needle.len() <= compact_hay.len() {
            let matched =
                (0..compact_needle.len()).all(|j| compact_hay[i + j].0 == compact_needle[j]);
            if matched {
                let start_b = compact_hay[i].1;
                let end_b = compact_hay[i + compact_needle.len() - 1].2;
                ranges.push((start_b, end_b, true));
                i += compact_needle.len();
            } else {
                i += 1;
            }
        }
    }

    ranges
}

/// Searches OCR observations for `query` (supports `|`-separated OR terms) and resolves
/// each match to its **exact sub-range screen bounding box** and center coordinates.
pub fn find_ocr_matches(
    observations: &[OcrObservation],
    window_bounds: Rect,
    query: &str,
) -> Vec<OcrMatch> {
    let terms: Vec<&str> = query
        .split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }

    let mut matches: Vec<OcrMatch> = Vec::new();
    for obs in observations {
        let trimmed_full = obs.text.trim();
        if trimmed_full.is_empty() {
            continue;
        }
        for term in &terms {
            let ranges = find_substring_ranges(&obs.text, term);
            for (byte_start, byte_end, was_compact) in ranges {
                let sub_norm = obs.sub_box_for_byte_range(byte_start, byte_end);
                let screen_rect = sub_norm.to_screen_rect(window_bounds);
                let (cx, cy) = screen_rect.center();
                let matched_slice = obs
                    .text
                    .get(byte_start..byte_end)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(term)
                    .to_string();

                let is_exact_full = trimmed_full.eq_ignore_ascii_case(term);
                let is_prefix = byte_start == 0;
                let base_score: u32 = if is_exact_full {
                    1000
                } else if !was_compact && is_prefix {
                    880
                } else if !was_compact {
                    800
                } else if is_prefix {
                    760
                } else {
                    720
                };
                // Tighter/shorter lines score slightly higher than long paragraphs containing the word.
                let ratio_bonus = ((matched_slice.chars().count() * 60)
                    / trimmed_full.chars().count().max(1)) as u32;
                let conf_bonus = (obs.confidence.clamp(0.0, 1.0) * 20.0).round() as u32;
                let score = base_score + ratio_bonus.min(60) + conf_bonus;

                matches.push(OcrMatch {
                    matched_text: matched_slice,
                    full_text: trimmed_full.to_string(),
                    confidence: obs.confidence,
                    bounds: screen_rect,
                    center_x: cx,
                    center_y: cy,
                    score,
                });
            }
        }
    }

    matches.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| {
                a.center_y
                    .partial_cmp(&b.center_y)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| {
                a.center_x
                    .partial_cmp(&b.center_x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    // Deduplicate near-identical matches (e.g., overlapping OR terms hitting the same word)
    let mut deduped: Vec<OcrMatch> = Vec::with_capacity(matches.len());
    for m in matches {
        let dup = deduped.iter().any(|existing| {
            (existing.center_x - m.center_x).abs() < 6.0
                && (existing.center_y - m.center_y).abs() < 6.0
                && existing.matched_text.eq_ignore_ascii_case(&m.matched_text)
        });
        if !dup {
            deduped.push(m);
        }
    }
    deduped
}

/// Converts all visible OCR observations on a window into `OcrMatch` entries sorted in reading
/// order (top-to-bottom, left-to-right). Used for explicit `observe(ocr: true)` without `query`.
pub fn observations_to_all_matches(
    observations: &[OcrObservation],
    window_bounds: Rect,
    limit: usize,
) -> Vec<OcrMatch> {
    let mut out: Vec<OcrMatch> = observations
        .iter()
        .filter_map(|obs| {
            let trimmed = obs.text.trim();
            if trimmed.is_empty() {
                return None;
            }
            let rect = obs.bbox.to_screen_rect(window_bounds);
            let (cx, cy) = rect.center();
            Some(OcrMatch {
                matched_text: trimmed.to_string(),
                full_text: trimmed.to_string(),
                confidence: obs.confidence,
                bounds: rect,
                center_x: cx,
                center_y: cy,
                score: (obs.confidence.clamp(0.0, 1.0) * 100.0).round() as u32,
            })
        })
        .collect();

    out.sort_by(|a, b| {
        let row_a = (a.center_y / 12.0).round() as i32;
        let row_b = (b.center_y / 12.0).round() as i32;
        row_a.cmp(&row_b).then_with(|| {
            a.center_x
                .partial_cmp(&b.center_x)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    out.truncate(limit);
    out
}

#[cfg(target_os = "macos")]
mod ffi {
    use std::ffi::{CStr, c_char};

    unsafe extern "C" {
        pub fn skyglide_vision_ocr_warmup();
        pub fn skyglide_vision_ocr_recognize_json(
            image_bytes: *const u8,
            len: usize,
            min_text_height: f32,
            out_error: *mut *mut c_char,
        ) -> *mut c_char;
        pub fn skyglide_vision_ocr_free_str(ptr: *mut c_char);
    }

    pub fn take_c_string(ptr: *mut c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: `ptr` was heap-allocated by `strdup` inside `macos_vision_ocr.m` and is freed below.
        let s = unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() };
        unsafe {
            skyglide_vision_ocr_free_str(ptr);
        }
        Some(s)
    }
}

/// Pre-warms Apple Vision's accurate zh-Hans/zh-Hant/en-US model once on a detached background
/// thread so subsequent on-demand OCR calls complete in ~170-350ms without cold model load latency.
pub fn warmup_vision_ocr_background() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::thread::Builder::new()
            .name("skyglide-vision-ocr-warmup".to_string())
            .spawn(|| {
                // SAFETY: Pure idempotent `dispatch_once` warmup in `macos_vision_ocr.m`.
                unsafe {
                    ffi::skyglide_vision_ocr_warmup();
                }
            });
    }
}

/// Runs in-process Apple Vision `VNRecognizeTextRequest` on encoded PNG/JPEG/HEIC image bytes.
pub fn recognize_image_bytes_sync(
    image_bytes: &[u8],
    min_text_height: f32,
) -> Result<Vec<OcrObservation>, PlatformError> {
    #[cfg(target_os = "macos")]
    {
        if image_bytes.is_empty() {
            return Err(PlatformError::ActionFailed(
                "cannot run Vision OCR on empty image bytes".to_string(),
            ));
        }
        let mut err_ptr: *mut std::ffi::c_char = std::ptr::null_mut();
        // SAFETY: `image_bytes` slice is valid for the duration of the synchronous FFI call.
        let json_ptr = unsafe {
            ffi::skyglide_vision_ocr_recognize_json(
                image_bytes.as_ptr(),
                image_bytes.len(),
                min_text_height,
                &mut err_ptr,
            )
        };
        if json_ptr.is_null() {
            let err_msg = ffi::take_c_string(err_ptr)
                .unwrap_or_else(|| "Apple Vision OCR failed".to_string());
            return Err(PlatformError::ActionFailed(err_msg));
        }
        let json_str = ffi::take_c_string(json_ptr).unwrap_or_else(|| "[]".to_string());
        serde_json::from_str::<Vec<OcrObservation>>(&json_str).map_err(|e| {
            PlatformError::ActionFailed(format!("failed to parse Vision OCR JSON: {e}"))
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (image_bytes, min_text_height);
        Err(PlatformError::Unsupported(
            "Apple Vision OCR is only supported on macOS".to_string(),
        ))
    }
}

pub async fn recognize_image_bytes(
    image_bytes: &[u8],
) -> Result<Vec<OcrObservation>, PlatformError> {
    let owned = image_bytes.to_vec();
    tokio::task::spawn_blocking(move || recognize_image_bytes_sync(&owned, DEFAULT_MIN_TEXT_HEIGHT))
        .await
        .map_err(|e| PlatformError::ActionFailed(format!("Vision OCR task panicked: {e}")))?
}
