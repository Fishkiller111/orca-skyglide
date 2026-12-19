use crate::engine::snapshot::{IndexedElement, is_interactive_role};
use crate::platform::{Rect, WindowInfo};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::time::Instant;

pub const TILE_GRID_DIM: usize = 8;
pub const MAX_VISION_IMAGE_WIDTH: u32 = 1280;
pub const DEFAULT_VISION_JPEG_QUALITY: u8 = 75;
const MAX_SOM_MARKS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SomMark {
    pub id: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub center_x: u16,
    pub center_y: u16,
    pub label: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PixelDiffResult {
    pub frame_changed: bool,
    pub changed_ratio: f32,
    pub changed_tiles: Vec<Rect>,
    pub changed_tile_count: usize,
    pub total_tiles: usize,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct TileFrameSignature {
    pub width: u32,
    pub height: u32,
    pub grid_cols: usize,
    pub grid_rows: usize,
    pub hashes: Vec<[u8; 16]>,
}

#[derive(Debug, Clone)]
pub struct DecodedRgbaImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SomAnnotationOptions {
    /// `Some(true)` always draws the 10x10 normalized coordinate grid;
    /// `Some(false)` never draws it;
    /// `None` draws it automatically when AX marks are sparse (< 3 marks).
    pub draw_grid: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct EncodedVisionImage {
    pub bytes: Vec<u8>,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct SomAnnotationResult {
    pub annotated_bytes: Vec<u8>,
    pub mime_type: String,
    pub marks: Vec<SomMark>,
    pub width: u32,
    pub height: u32,
    pub grid_drawn: bool,
    pub elapsed_ms: u64,
}

/// Decodes arbitrary PNG bytes (RGB, RGBA, Grayscale, Indexed, 8/16-bit) into tightly packed RGBA8.
pub fn decode_png_rgba(png_bytes: &[u8]) -> Result<DecodedRgbaImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("png decode header failed: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("png decode frame failed: {e}"))?;
    let raw = &buf[..info.buffer_size()];
    let width = info.width;
    let height = info.height;
    let pixel_count = (width as usize).saturating_mul(height as usize);
    let mut rgba = Vec::with_capacity(pixel_count * 4);

    match info.color_type {
        png::ColorType::Rgba => {
            rgba.extend_from_slice(raw);
        }
        png::ColorType::Rgb => {
            for chunk in raw.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for chunk in raw.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in raw {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        other => {
            return Err(format!("unsupported decoded PNG color type: {other:?}"));
        }
    }

    if rgba.len() != pixel_count * 4 {
        return Err(format!(
            "decoded RGBA buffer size mismatch: got {}, expected {}",
            rgba.len(),
            pixel_count * 4
        ));
    }

    Ok(DecodedRgbaImage {
        width,
        height,
        data: rgba,
    })
}

/// Encodes an RGBA8 image into fast PNG bytes using pure Rust.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity((rgba.len() / 4).max(1024));
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Sub);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png encode header failed: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("png encode data failed: {e}"))?;
    }
    Ok(out)
}

#[cfg(target_os = "macos")]
mod jpeg_ffi {
    use std::ffi::{CStr, c_char};

    unsafe extern "C" {
        pub fn skyglide_encode_rgba_jpeg(
            rgba: *const u8,
            width: u32,
            height: u32,
            quality: f32,
            out_len: *mut usize,
            out_error: *mut *mut c_char,
        ) -> *mut u8;
        pub fn skyglide_free_bytes(ptr: *mut u8);
        pub fn skyglide_vision_ocr_free_str(ptr: *mut c_char);
    }

    pub fn take_err(ptr: *mut c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: `ptr` was allocated by `strdup` in `macos_vision_ocr.m` and freed below.
        let s = unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() };
        unsafe {
            skyglide_vision_ocr_free_str(ptr);
        }
        Some(s)
    }
}

/// Downscales an RGBA8 image to at most `max_width` pixels wide while preserving aspect ratio,
/// using a fast separable 2-pass Triangle filter (anti-aliased UI text without blurring).
/// Returns an unmodified clone if `img.width <= max_width`.
pub fn resize_rgba_max_width(img: &DecodedRgbaImage, max_width: u32) -> DecodedRgbaImage {
    if img.width == 0 || img.height == 0 || max_width == 0 || img.width <= max_width {
        return img.clone();
    }

    let src_w = img.width as usize;
    let src_h = img.height as usize;
    let dst_w = max_width as usize;
    let dst_h = ((img.height as f64 * dst_w as f64) / img.width as f64)
        .round()
        .max(1.0) as usize;

    let build_weights = |src_len: usize, dst_len: usize| -> Vec<Vec<(usize, f32)>> {
        let scale = (src_len as f64) / (dst_len as f64);
        let radius = scale.max(1.0);
        let mut table = Vec::with_capacity(dst_len);
        for d in 0..dst_len {
            let center = (d as f64 + 0.5) * scale - 0.5;
            let start = (center - radius).floor().max(0.0) as usize;
            let end = (center + radius).ceil().min((src_len - 1) as f64) as usize;
            let mut entries = Vec::with_capacity(end - start + 1);
            let mut sum = 0.0f64;
            for s in start..=end {
                let dist = (s as f64 - center).abs();
                let w = (1.0 - dist / radius).max(0.0);
                if w > 0.0 {
                    entries.push((s, w as f32));
                    sum += w;
                }
            }
            if sum > 0.0 {
                let inv = (1.0 / sum) as f32;
                for (_, w) in &mut entries {
                    *w *= inv;
                }
            } else {
                let nearest = (center.round().clamp(0.0, (src_len - 1) as f64)) as usize;
                entries.push((nearest, 1.0));
            }
            table.push(entries);
        }
        table
    };

    let x_weights = build_weights(src_w, dst_w);
    let y_weights = build_weights(src_h, dst_h);

    // Pass 1: horizontal resample (src_w x src_h -> dst_w x src_h)
    let mut temp = vec![0u8; dst_w * src_h * 4];
    for y in 0..src_h {
        let src_row = y * src_w;
        let tmp_row = y * dst_w;
        for (dx, taps) in x_weights.iter().enumerate() {
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            for &(sx, w) in taps {
                let idx = (src_row + sx) * 4;
                r += img.data[idx] as f32 * w;
                g += img.data[idx + 1] as f32 * w;
                b += img.data[idx + 2] as f32 * w;
            }
            let out_idx = (tmp_row + dx) * 4;
            temp[out_idx] = r.round().clamp(0.0, 255.0) as u8;
            temp[out_idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            temp[out_idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            temp[out_idx + 3] = 255;
        }
    }

    // Pass 2: vertical resample (dst_w x src_h -> dst_w x dst_h)
    let mut out = vec![0u8; dst_w * dst_h * 4];
    for (dy, taps) in y_weights.iter().enumerate() {
        let dst_row = dy * dst_w;
        for dx in 0..dst_w {
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            for &(sy, w) in taps {
                let idx = (sy * dst_w + dx) * 4;
                r += temp[idx] as f32 * w;
                g += temp[idx + 1] as f32 * w;
                b += temp[idx + 2] as f32 * w;
            }
            let out_idx = (dst_row + dx) * 4;
            out[out_idx] = r.round().clamp(0.0, 255.0) as u8;
            out[out_idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            out[out_idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            out[out_idx + 3] = 255;
        }
    }

    DecodedRgbaImage {
        width: dst_w as u32,
        height: dst_h as u32,
        data: out,
    }
}

/// Encodes an RGBA8 image into compact JPEG bytes (quality 10..=100) using macOS ImageIO.
pub fn encode_jpeg_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
) -> Result<Vec<u8>, String> {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if width == 0 || height == 0 || rgba.len() != expected {
        return Err(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        ));
    }
    #[cfg(target_os = "macos")]
    {
        let q = (quality.clamp(10, 100) as f32) / 100.0;
        let mut out_len: usize = 0;
        let mut err_ptr: *mut std::ffi::c_char = std::ptr::null_mut();
        // SAFETY: Valid RGBA buffer pointer and out parameters passed to native ImageIO helper.
        let ptr = unsafe {
            jpeg_ffi::skyglide_encode_rgba_jpeg(
                rgba.as_ptr(),
                width,
                height,
                q,
                &mut out_len,
                &mut err_ptr,
            )
        };
        if ptr.is_null() || out_len == 0 {
            if !ptr.is_null() {
                unsafe {
                    jpeg_ffi::skyglide_free_bytes(ptr);
                }
            }
            let msg = jpeg_ffi::take_err(err_ptr)
                .unwrap_or_else(|| "ImageIO JPEG encode failed".to_string());
            return Err(msg);
        }
        // SAFETY: `ptr` points to `out_len` heap bytes allocated via `malloc` and freed immediately after copy.
        let slice = unsafe { std::slice::from_raw_parts(ptr, out_len) };
        let bytes = slice.to_vec();
        unsafe {
            jpeg_ffi::skyglide_free_bytes(ptr);
        }
        Ok(bytes)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = quality;
        Err("compact JPEG encoding is only supported on macOS".to_string())
    }
}

/// Downscales an RGBA image to `<= max_width` and encodes as compact JPEG (`image/jpeg`).
pub fn prepare_compact_jpeg(
    decoded: &DecodedRgbaImage,
    max_width: u32,
    quality: u8,
) -> Result<EncodedVisionImage, String> {
    let resized = resize_rgba_max_width(decoded, max_width);
    let bytes = encode_jpeg_rgba(resized.width, resized.height, &resized.data, quality)?;
    Ok(EncodedVisionImage {
        bytes,
        mime_type: "image/jpeg".to_string(),
        width: resized.width,
        height: resized.height,
    })
}

/// Computes an 8x8 tile-grid blake3 signature over an RGBA8 frame.
pub fn compute_tile_signature(img: &DecodedRgbaImage) -> TileFrameSignature {
    let cols = (img.width as usize).clamp(1, TILE_GRID_DIM);
    let rows = (img.height as usize).clamp(1, TILE_GRID_DIM);
    let mut hashes = Vec::with_capacity(cols * rows);
    let w = img.width as usize;
    let h = img.height as usize;

    for ty in 0..rows {
        let y0 = ty * h / rows;
        let y1 = ((ty + 1) * h / rows).max(y0 + 1).min(h);
        for tx in 0..cols {
            let x0 = tx * w / cols;
            let x1 = ((tx + 1) * w / cols).max(x0 + 1).min(w);
            let mut hasher = blake3::Hasher::new();
            for y in y0..y1 {
                let start = (y * w + x0) * 4;
                let end = (y * w + x1) * 4;
                hasher.update(&img.data[start..end]);
            }
            let digest = hasher.finalize();
            let mut short = [0u8; 16];
            short.copy_from_slice(&digest.as_bytes()[..16]);
            hashes.push(short);
        }
    }

    TileFrameSignature {
        width: img.width,
        height: img.height,
        grid_cols: cols,
        grid_rows: rows,
        hashes,
    }
}

/// Compares two tile signatures and returns changed ratio and changed tile pixel rects.
pub fn diff_tile_signatures(
    prev: Option<&TileFrameSignature>,
    curr: &TileFrameSignature,
) -> PixelDiffResult {
    let total_tiles = curr.grid_cols * curr.grid_rows;
    let Some(prev) = prev else {
        return PixelDiffResult {
            frame_changed: true,
            changed_ratio: 1.0,
            changed_tiles: vec![Rect {
                x: 0.0,
                y: 0.0,
                width: curr.width as f64,
                height: curr.height as f64,
            }],
            changed_tile_count: total_tiles,
            total_tiles,
            width: curr.width,
            height: curr.height,
        };
    };

    if prev.width != curr.width
        || prev.height != curr.height
        || prev.grid_cols != curr.grid_cols
        || prev.grid_rows != curr.grid_rows
        || prev.hashes.len() != curr.hashes.len()
    {
        return PixelDiffResult {
            frame_changed: true,
            changed_ratio: 1.0,
            changed_tiles: vec![Rect {
                x: 0.0,
                y: 0.0,
                width: curr.width as f64,
                height: curr.height as f64,
            }],
            changed_tile_count: total_tiles,
            total_tiles,
            width: curr.width,
            height: curr.height,
        };
    }

    let w = curr.width as usize;
    let h = curr.height as usize;
    let cols = curr.grid_cols;
    let rows = curr.grid_rows;
    let mut changed_tiles = Vec::new();

    for ty in 0..rows {
        let y0 = ty * h / rows;
        let y1 = ((ty + 1) * h / rows).max(y0 + 1).min(h);
        for tx in 0..cols {
            let idx = ty * cols + tx;
            if prev.hashes[idx] != curr.hashes[idx] {
                let x0 = tx * w / cols;
                let x1 = ((tx + 1) * w / cols).max(x0 + 1).min(w);
                changed_tiles.push(Rect {
                    x: x0 as f64,
                    y: y0 as f64,
                    width: (x1 - x0) as f64,
                    height: (y1 - y0) as f64,
                });
            }
        }
    }

    let changed_tile_count = changed_tiles.len();
    let changed_ratio = if total_tiles == 0 {
        0.0
    } else {
        (changed_tile_count as f32) / (total_tiles as f32)
    };

    PixelDiffResult {
        frame_changed: changed_tile_count > 0,
        changed_ratio,
        changed_tiles,
        changed_tile_count,
        total_tiles,
        width: curr.width,
        height: curr.height,
    }
}

/// Extracts SoM marks from AX elements within a window, mapping bounds into image pixel space
/// and computing normalized `0..999` center coordinates.
pub fn build_som_marks(
    window: &WindowInfo,
    elements: &[IndexedElement],
    img_width: u32,
    img_height: u32,
) -> Vec<SomMark> {
    let win_w = window.bounds.width.max(1.0);
    let win_h = window.bounds.height.max(1.0);
    let scale_x = (img_width as f64) / win_w;
    let scale_y = (img_height as f64) / win_h;

    let allow_window_marks = window.app_name.eq_ignore_ascii_case("Screen");
    let mut marks = Vec::new();
    for el in elements {
        if marks.len() >= MAX_SOM_MARKS {
            break;
        }
        let is_eligible =
            is_interactive_role(&el.role) || (allow_window_marks && el.role == "AXWindow");
        if !is_eligible || !el.enabled {
            continue;
        }
        let Some(bounds) = el.bounds else {
            continue;
        };
        if bounds.width < 2.0 || bounds.height < 2.0 {
            continue;
        }
        // Clip element rect to window bounds.
        let rel_x = bounds.x - window.bounds.x;
        let rel_y = bounds.y - window.bounds.y;
        if rel_x + bounds.width <= 0.0
            || rel_y + bounds.height <= 0.0
            || rel_x >= win_w
            || rel_y >= win_h
        {
            continue;
        }
        let clipped_x = rel_x.clamp(0.0, win_w);
        let clipped_y = rel_y.clamp(0.0, win_h);
        let clipped_x2 = (rel_x + bounds.width).clamp(0.0, win_w);
        let clipped_y2 = (rel_y + bounds.height).clamp(0.0, win_h);
        let clipped_w = (clipped_x2 - clipped_x).max(1.0);
        let clipped_h = (clipped_y2 - clipped_y).max(1.0);

        let cx_norm = (((clipped_x + clipped_w * 0.5) / win_w).clamp(0.0, 1.0) * 999.0).round();
        let cy_norm = (((clipped_y + clipped_h * 0.5) / win_h).clamp(0.0, 1.0) * 999.0).round();

        let id = marks.len() + 1;
        marks.push(SomMark {
            id,
            x: (clipped_x * scale_x).round(),
            y: (clipped_y * scale_y).round(),
            width: (clipped_w * scale_x).round().max(1.0),
            height: (clipped_h * scale_y).round().max(1.0),
            center_x: (cx_norm as u16).min(999),
            center_y: (cy_norm as u16).min(999),
            label: el.label.clone(),
            role: el.role.clone(),
        });
    }

    marks
}

/// Downscales a decoded RGBA screenshot to `<= 1280px` wide, annotates it with crisp
/// Set-of-Mark numbered boxes (`#1`, `#2`, ...) and an optional 10x10 normalized coordinate grid
/// (`0..999`, labeled `100..900`), and encodes as compact JPEG (`image/jpeg`, quality 75).
pub fn annotate_som_image(
    decoded: &DecodedRgbaImage,
    window: &WindowInfo,
    elements: &[IndexedElement],
    opts: SomAnnotationOptions,
) -> Result<SomAnnotationResult, String> {
    let t0 = Instant::now();
    let resized = resize_rgba_max_width(decoded, MAX_VISION_IMAGE_WIDTH);
    let mut canvas = resized.data;
    let w = resized.width as usize;
    let h = resized.height as usize;

    let marks = build_som_marks(window, elements, resized.width, resized.height);
    let draw_grid = opts.draw_grid.unwrap_or(marks.len() < 3);

    let font_scale = if w >= 900 || h >= 700 { 2 } else { 1 };

    if draw_grid && w >= 40 && h >= 40 {
        draw_normalized_grid(&mut canvas, w, h, font_scale);
    }

    const PALETTE: [[u8; 4]; 4] = [
        [34, 211, 238, 255],  // cyan
        [251, 191, 36, 255],  // amber
        [52, 211, 153, 255],  // emerald
        [244, 114, 182, 255], // rose
    ];

    let border_thickness = if font_scale >= 2 { 2 } else { 1 };
    for mark in &marks {
        let accent = PALETTE[(mark.id - 1) % PALETTE.len()];
        let rx = (mark.x as i32).clamp(0, w.saturating_sub(1) as i32);
        let ry = (mark.y as i32).clamp(0, h.saturating_sub(1) as i32);
        let rw = (mark.width as i32).max(2);
        let rh = (mark.height as i32).max(2);

        // Dark outer contrast outline for bright backgrounds
        stroke_rect(
            &mut canvas,
            w,
            h,
            rx - 1,
            ry - 1,
            rw + 2,
            rh + 2,
            1,
            [12, 18, 30, 210],
        );
        // Subtle translucent interior wash
        fill_rect_blend(
            &mut canvas,
            w,
            h,
            rx,
            ry,
            rw,
            rh,
            [accent[0], accent[1], accent[2], 24],
        );
        // Vivid crisp bounding box
        stroke_rect(&mut canvas, w, h, rx, ry, rw, rh, border_thickness, accent);

        // Tag pill `#N` at top-left of mark
        let tag = format!("#{}", mark.id);
        let pad_x = 3 * font_scale;
        let pad_y = 2 * font_scale;
        let text_w = measure_text_width(&tag, font_scale);
        let text_h = 7 * font_scale;
        let pill_w = text_w + pad_x * 2;
        let pill_h = text_h + pad_y * 2;

        let pill_x = rx.clamp(0, (w as i32 - pill_w as i32).max(0));
        let pill_y = if ry >= pill_h as i32 {
            ry - pill_h as i32
        } else {
            ry.clamp(0, (h as i32 - pill_h as i32).max(0))
        };

        fill_rect_blend(
            &mut canvas,
            w,
            h,
            pill_x,
            pill_y,
            pill_w as i32,
            pill_h as i32,
            [15, 23, 42, 232],
        );
        stroke_rect(
            &mut canvas,
            w,
            h,
            pill_x,
            pill_y,
            pill_w as i32,
            pill_h as i32,
            1,
            accent,
        );
        draw_text(
            &mut canvas,
            w,
            h,
            pill_x + pad_x as i32,
            pill_y + pad_y as i32,
            &tag,
            font_scale,
            [255, 255, 255, 255],
        );
    }

    let (annotated_bytes, mime_type) = match encode_jpeg_rgba(
        resized.width,
        resized.height,
        &canvas,
        DEFAULT_VISION_JPEG_QUALITY,
    ) {
        Ok(jpeg) => (jpeg, "image/jpeg".to_string()),
        Err(_) => (
            encode_png_rgba(resized.width, resized.height, &canvas)?,
            "image/png".to_string(),
        ),
    };
    Ok(SomAnnotationResult {
        annotated_bytes,
        mime_type,
        marks,
        width: resized.width,
        height: resized.height,
        grid_drawn: draw_grid,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Convenience wrapper decoding PNG bytes, running SoM annotation, and returning annotated PNG + marks.
pub fn annotate_som_png(
    png_bytes: &[u8],
    window: &WindowInfo,
    elements: &[IndexedElement],
    opts: SomAnnotationOptions,
) -> Result<SomAnnotationResult, String> {
    let decoded = decode_png_rgba(png_bytes)?;
    annotate_som_image(&decoded, window, elements, opts)
}

/// Formats a compact human/LLM-readable legend of SoM marks for prompt injection.
pub fn format_som_marks_legend(marks: &[SomMark], grid_drawn: bool) -> String {
    let mut lines = Vec::new();
    if !marks.is_empty() {
        lines.push("Set-of-Mark targets (use `click #<id>` or `move #<id>`):".to_string());
        for m in marks.iter().take(48) {
            let lbl = if m.label.is_empty() {
                m.role.as_str()
            } else {
                m.label.as_str()
            };
            lines.push(format!(
                "  #{} \"{}\" [{}] center=({},{})",
                m.id, lbl, m.role, m.center_x, m.center_y
            ));
        }
    }
    if grid_drawn {
        lines.push(
            "A 10x10 normalized coordinate grid (0..999, labeled 100..900 on X/Y axes) is overlaid on the screenshot."
                .to_string(),
        );
    }
    lines.join("\n")
}

/// Creates a solid RGBA PNG of given size (helpful for deterministic tests and benchmarks).
pub fn make_solid_png(width: u32, height: u32, rgba: [u8; 4]) -> Result<Vec<u8>, String> {
    let count = (width as usize).saturating_mul(height as usize);
    let mut data = Vec::with_capacity(count * 4);
    for _ in 0..count {
        data.extend_from_slice(&rgba);
    }
    encode_png_rgba(width, height, &data)
}

fn draw_normalized_grid(canvas: &mut [u8], w: usize, h: usize, font_scale: usize) {
    let line_color = [56, 189, 248, 88]; // translucent cyan
    let shadow_color = [15, 23, 42, 64]; // subtle dark edge for contrast on white canvas
    let label_bg = [15, 23, 42, 200];
    let label_fg = [224, 242, 254, 245];

    for step in 1..10 {
        let coord = step * 100;
        let x = ((coord as f64 / 999.0) * (w.saturating_sub(1) as f64)).round() as i32;
        let y = ((coord as f64 / 999.0) * (h.saturating_sub(1) as f64)).round() as i32;

        // Vertical gridline
        fill_rect_blend(canvas, w, h, x + 1, 0, 1, h as i32, shadow_color);
        fill_rect_blend(canvas, w, h, x, 0, 1, h as i32, line_color);

        // Horizontal gridline
        fill_rect_blend(canvas, w, h, 0, y + 1, w as i32, 1, shadow_color);
        fill_rect_blend(canvas, w, h, 0, y, w as i32, 1, line_color);

        let label = coord.to_string();
        let tw = measure_text_width(&label, font_scale) as i32;
        let th = (7 * font_scale) as i32;
        let pad = (2 * font_scale) as i32;

        // Top X-axis label
        let lx = (x - tw / 2 - pad).clamp(2, (w as i32 - tw - pad * 2 - 2).max(2));
        fill_rect_blend(canvas, w, h, lx, 2, tw + pad * 2, th + pad * 2, label_bg);
        draw_text(
            canvas,
            w,
            h,
            lx + pad,
            2 + pad,
            &label,
            font_scale,
            label_fg,
        );

        // Left Y-axis label
        let ly = (y - th / 2 - pad).clamp(
            th + pad * 2 + 4,
            (h as i32 - th - pad * 2 - 2).max(th + pad * 2 + 4),
        );
        fill_rect_blend(canvas, w, h, 2, ly, tw + pad * 2, th + pad * 2, label_bg);
        draw_text(
            canvas,
            w,
            h,
            2 + pad,
            ly + pad,
            &label,
            font_scale,
            label_fg,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rect(
    canvas: &mut [u8],
    w: usize,
    h: usize,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    thickness: i32,
    color: [u8; 4],
) {
    if rw <= 0 || rh <= 0 || thickness <= 0 {
        return;
    }
    fill_rect_blend(canvas, w, h, x, y, rw, thickness, color);
    fill_rect_blend(canvas, w, h, x, y + rh - thickness, rw, thickness, color);
    fill_rect_blend(canvas, w, h, x, y, thickness, rh, color);
    fill_rect_blend(canvas, w, h, x + rw - thickness, y, thickness, rh, color);
}

#[allow(clippy::too_many_arguments)]
fn fill_rect_blend(
    canvas: &mut [u8],
    w: usize,
    h: usize,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    color: [u8; 4],
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + rw).clamp(0, w as i32) as usize;
    let y1 = (y + rh).clamp(0, h as i32) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let a = color[3] as u32;
    let inv_a = 255 - a;
    for py in y0..y1 {
        let row_base = py * w;
        for px in x0..x1 {
            let idx = (row_base + px) * 4;
            if a == 255 {
                canvas[idx] = color[0];
                canvas[idx + 1] = color[1];
                canvas[idx + 2] = color[2];
                canvas[idx + 3] = 255;
            } else {
                canvas[idx] = ((color[0] as u32 * a + canvas[idx] as u32 * inv_a) / 255) as u8;
                canvas[idx + 1] =
                    ((color[1] as u32 * a + canvas[idx + 1] as u32 * inv_a) / 255) as u8;
                canvas[idx + 2] =
                    ((color[2] as u32 * a + canvas[idx + 2] as u32 * inv_a) / 255) as u8;
                canvas[idx + 3] = 255;
            }
        }
    }
}

fn measure_text_width(text: &str, scale: usize) -> usize {
    let chars = text.chars().count();
    if chars == 0 {
        return 0;
    }
    (chars * 6 - 1) * scale
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    canvas: &mut [u8],
    w: usize,
    h: usize,
    x: i32,
    y: i32,
    text: &str,
    scale: usize,
    color: [u8; 4],
) {
    let mut cursor_x = x;
    for ch in text.chars() {
        let glyph = glyph_5x7(ch);
        for (row_idx, &row_bits) in glyph.iter().enumerate() {
            for col_idx in 0..5 {
                if (row_bits >> (4 - col_idx)) & 1 == 1 {
                    fill_rect_blend(
                        canvas,
                        w,
                        h,
                        cursor_x + (col_idx * scale) as i32,
                        y + (row_idx * scale) as i32,
                        scale as i32,
                        scale as i32,
                        color,
                    );
                }
            }
        }
        cursor_x += (6 * scale) as i32;
    }
}

/// Built-in 5x7 pixel bitmap font (pure Rust, zero system font dependencies).
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        '#' => [
            0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        _ => [0; 7],
    }
}
