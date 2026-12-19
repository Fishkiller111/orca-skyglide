use crate::engine::som::{
    DecodedRgbaImage, PixelDiffResult, TileFrameSignature, compute_tile_signature, decode_png_rgba,
    diff_tile_signatures,
};
use crate::platform::{PlatformError, WindowInfo};

#[derive(Debug, Clone)]
pub struct CapturedWindowFrame {
    pub png_bytes: Vec<u8>,
    pub decoded: DecodedRgbaImage,
    pub signature: TileFrameSignature,
    pub diff: PixelDiffResult,
}

/// Decodes a captured PNG and computes an incremental 8x8 tile-grid RGBA pixel diff against the
/// previous frame signature (if any). Pure Rust with zero native C image dependencies.
pub fn analyze_captured_png(
    png_bytes: Vec<u8>,
    previous: Option<&TileFrameSignature>,
) -> Result<CapturedWindowFrame, PlatformError> {
    let decoded = decode_png_rgba(&png_bytes).map_err(PlatformError::ActionFailed)?;
    let signature = compute_tile_signature(&decoded);
    let diff = diff_tile_signatures(previous, &signature);
    Ok(CapturedWindowFrame {
        png_bytes,
        decoded,
        signature,
        diff,
    })
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

#[cfg(target_os = "macos")]
pub fn screen_recording_granted() -> bool {
    // SAFETY: Pure query function with no pointer arguments.
    unsafe { CGPreflightScreenCaptureAccess() }
}

#[cfg(not(target_os = "macos"))]
pub fn screen_recording_granted() -> bool {
    false
}

/// Capture a single window as PNG bytes via macOS `screencapture` (uses ScreenCaptureKit
/// under the hood on modern macOS without deprecated CGWindowListCreateImage symbols).
#[cfg(target_os = "macos")]
pub async fn capture_window_png(window: &WindowInfo) -> Result<Vec<u8>, PlatformError> {
    if !screen_recording_granted() {
        return Err(PlatformError::ScreenRecordingDenied);
    }

    let tmp_path = std::env::temp_dir().join(format!(
        "skyglide-cap-{}-{}.png",
        window.window_id,
        uuid::Uuid::new_v4()
    ));

    let mut cmd = tokio::process::Command::new("/usr/sbin/screencapture");
    cmd.arg("-x").arg("-t").arg("png");
    if window.window_id > 0 {
        cmd.arg("-o").arg("-l").arg(window.window_id.to_string());
    } else {
        // Capture main display so logical bounds align with `primary_display_bounds()`.
        cmd.arg("-m");
    }
    let status = cmd
        .arg(&tmp_path)
        .status()
        .await
        .map_err(|e| PlatformError::ActionFailed(format!("screencapture spawn failed: {e}")))?;

    if !status.success() {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(PlatformError::ActionFailed(format!(
            "screencapture exited with {status}"
        )));
    }

    let bytes = tokio::fs::read(&tmp_path)
        .await
        .map_err(|e| PlatformError::ActionFailed(format!("failed reading screenshot: {e}")))?;
    let _ = tokio::fs::remove_file(&tmp_path).await;
    Ok(bytes)
}

#[cfg(not(target_os = "macos"))]
pub async fn capture_window_png(_window: &WindowInfo) -> Result<Vec<u8>, PlatformError> {
    Err(PlatformError::Unsupported(
        "window capture only supported on macOS".to_string(),
    ))
}
