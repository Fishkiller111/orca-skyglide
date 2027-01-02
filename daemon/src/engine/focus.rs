//! Observe foreground ownership without ever activating the previous app. A return
//! to the original window cannot erase a transition observed during dispatch.
use super::super::{
    config::ExecutionMode,
    platform::{PlatformDriver, PlatformError},
};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use tokio::{
    task::JoinHandle,
    time::{Duration, sleep},
};

pub(super) struct FocusWatch {
    initial: Option<(i32, Option<u32>)>,
    changed: Arc<AtomicU8>,
    monitor: Option<JoinHandle<()>>,
    mode: ExecutionMode,
}
impl FocusWatch {
    // No foreground is expected for preview or drive. For background input,
    // neither an absent identity nor a stable PID alone proves preservation.
    pub async fn for_input(
        driver: &Arc<dyn PlatformDriver>,
        mode: ExecutionMode,
    ) -> Result<Self, PlatformError> {
        let watch = Self::start(driver, mode).await;
        if mode == ExecutionMode::Background && !watch.bounded() {
            return Err(PlatformError::ActionFailed(
                "background_unavailable: focus_unconfirmed".into(),
            ));
        }
        Ok(watch)
    }

    pub async fn start(driver: &Arc<dyn PlatformDriver>, mode: ExecutionMode) -> Self {
        let initial = if mode == ExecutionMode::Background {
            driver.focus_identity().await
        } else {
            None
        };
        let changed = Arc::new(AtomicU8::new(0));
        let monitor = initial.map(|original| {
            let changed = changed.clone();
            let driver = driver.clone();
            tokio::spawn(async move {
                loop {
                    sleep(Duration::from_millis(20)).await;
                    let sample = driver.focus_identity().await;
                    if sample != Some(original) {
                        record(&changed, original, sample);
                        break;
                    }
                }
            })
        });
        Self {
            initial,
            changed,
            monitor,
            mode,
        }
    }
    pub fn observed_change(&self) -> bool {
        self.changed.load(Ordering::Acquire) != 0
    }
    pub fn reason(&self) -> &'static str {
        match self.changed.load(Ordering::Acquire) {
            1 => "focus_same_process_window_switch",
            2 => "focus_application_switch",
            5 | 6 => "focus_transient_switch",
            _ => "focus_unconfirmed",
        }
    }
    pub fn bounded(&self) -> bool {
        matches!(self.initial, Some((pid, Some(id))) if pid > 0 && id != 0)
    }
    pub(super) fn protected_window(
        &self,
        lease: std::sync::Weak<()>,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Option<crate::platform::ProtectedWindow> {
        let (pid, Some(window)) = self.initial? else {
            return None;
        };
        (self.bounded() && !self.observed_change()).then(|| crate::platform::ProtectedWindow {
            pid,
            window,
            changed: self.changed.clone(),
            lease,
            cancel: cancel.clone(),
        })
    }
    pub fn owns_target(&self, pid: i32, window: u32) -> bool {
        self.initial == Some((pid, Some(window)))
    }
    pub async fn preserved(&self, d: &dyn PlatformDriver) -> Option<bool> {
        if self.mode == ExecutionMode::Preview {
            return Some(true);
        }
        if self.mode == ExecutionMode::Background && !self.bounded() {
            return Some(false);
        }
        let initial = self.initial?;
        let sample = d.focus_identity().await;
        if sample != Some(initial) {
            record(&self.changed, initial, sample);
        } else if self.observed_change() {
            self.changed.fetch_or(4, Ordering::AcqRel);
        }
        Some(!self.observed_change())
    }
}
// AX exposes ownership but cannot reliably identify who initiated a switch.
fn record(flag: &AtomicU8, initial: (i32, Option<u32>), sample: Option<(i32, Option<u32>)>) {
    let event = match sample {
        Some((pid, Some(id))) if pid == initial.0 && id != 0 => 1,
        Some((pid, _)) if pid > 0 && pid != initial.0 => 2,
        _ => 3,
    };
    let _ = flag.compare_exchange(0, event, Ordering::AcqRel, Ordering::Acquire);
}
impl Drop for FocusWatch {
    fn drop(&mut self) {
        // A cancelled caller can drop the future while its AX worker is queued.
        let _ = self
            .changed
            .compare_exchange(0, 3, Ordering::AcqRel, Ordering::Acquire);
        if let Some(m) = self.monitor.take() {
            m.abort();
        }
    }
}

#[cfg(test)]
mod launch_watch_tests {
    use super::*;
    use crate::platform::mock::MockPlatformDriver;

    #[tokio::test]
    async fn restored_identity_cannot_clear_missing_or_changed_sample() {
        let driver = MockPlatformDriver::with_demo_desktop();
        let initial = driver.focus_identity().await.unwrap();
        let (pid, Some(id)) = initial else { panic!() };
        for (sample, code, reason) in [
            (None, 3, "focus_unconfirmed"),
            (Some((pid, None)), 3, "focus_unconfirmed"),
            (Some((pid, Some(0))), 3, "focus_unconfirmed"),
            (Some((0, Some(id))), 3, "focus_unconfirmed"),
            (Some((pid, Some(id + 1))), 1, "focus_transient_switch"),
            (Some((pid + 1, Some(id))), 2, "focus_transient_switch"),
        ] {
            let watch = FocusWatch {
                initial: Some(initial),
                changed: Arc::new(AtomicU8::new(0)),
                monitor: None,
                mode: ExecutionMode::Background,
            };
            record(&watch.changed, initial, sample);
            assert_eq!(watch.changed.load(Ordering::Acquire), code);
            assert_eq!(watch.preserved(&driver).await, Some(false));
            assert_eq!(watch.reason(), reason);
        }
    }
}
