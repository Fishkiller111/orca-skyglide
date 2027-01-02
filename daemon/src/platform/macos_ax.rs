use crate::engine::dsl::clean_target_with_hint;
use crate::platform::{
    AX_WALK_BUDGET_MS, AppInfo, AxNode, BackgroundLaunchOutcome, ClickKind, DiscoveredAppInfo,
    DockItemInfo, KeyChord, MAX_VISITED_NO_QUERY, MAX_VISITED_WITH_QUERY, ObserveOptions,
    PermissionStatus, PlatformDriver, PlatformError, QueryMatcher, RawAxTree, Rect, ScrollInfo,
    TargetSelector, VirtualSurface, WEB_AREA_MAX_DEPTH, WatchSubscription, WindowInfo,
    app_aliases_for, app_name_matches, canonical_open_name, dock_spatial_bonus,
    extract_browser_url_from_ax_tree, extract_menus_from_ax_node, extract_scroll_info_from_ax_tree,
    has_meaningful_web_action, is_browser_app, is_chromium_family_app, is_transparent_web_wrapper,
    is_web_node_pruned_by_geometry, macos_screen, normalize_browser_url_candidate, score_app_name,
    select_best_window, validate_launch_url,
};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

// The bound AX window may itself be a dialog returned again in AXWindows.
// Retain the modal barrier but never index its action subtree a second time.
#[cfg(any(target_os = "macos", test))]
fn modal_entry(same_root: bool, path: String, walk: impl FnOnce(String) -> AxNode) -> AxNode {
    if same_root {
        return AxNode {
            path,
            role: "AXDialog".into(),
            ..Default::default()
        };
    }
    walk(path)
}

#[cfg(test)]
#[test]
fn bound_modal_preserves_barrier_without_repeating_actions() {
    let button = AxNode {
        role: "AXButton".into(),
        label: Some("M4Check42".into()),
        ..Default::default()
    };
    let walk = |path| AxNode {
        path,
        role: "AXDialog".into(),
        children: vec![button.clone()],
        ..Default::default()
    };
    let alias = modal_entry(true, "popup.0".into(), walk);
    assert_eq!(alias.role, "AXDialog");
    assert!(alias.actions.is_empty() && alias.children.is_empty());
    let other = modal_entry(false, "popup.1".into(), walk);
    assert_eq!(other.children.len(), 1);
    assert_eq!(other.children[0].effective_text(), "M4Check42");
}

// Query only the protected foreground window. A direct AX read resolves its
// exact CG record before the first system AX query. It never replaces that query.
#[cfg(any(target_os = "macos", test))]
const FOCUS_BUDGET: Duration = Duration::from_millis(250);

#[cfg(any(target_os = "macos", test))]
type Binding = Result<(i32, u32), &'static str>;

#[cfg(any(target_os = "macos", test))]
fn ordered_focus(
    mut front: impl FnMut() -> Option<i32>,
    mut direct: impl FnMut(i32) -> Binding,
    system: impl FnOnce(i32) -> Binding,
    elapsed: impl Fn() -> Duration,
) -> Binding {
    let pid = front().filter(|&p| p > 0).ok_or("workspace_unavailable")?;
    let first = direct(pid)?;
    if first.0 != pid || first.1 == 0 {
        return Err("window_unbound");
    }
    let mut check = || {
        if front() != Some(pid) {
            return Err("process_takeover");
        }
        if elapsed() >= FOCUS_BUDGET {
            return Err("focus_stale");
        }
        Ok(())
    };
    check()?;
    if system(pid)? != first {
        return Err("system_mismatch");
    }
    check()?;
    if direct(pid)? != first {
        return Err("window_takeover");
    }
    check()?;
    Ok(first)
}

#[cfg(test)]
mod ordered_focus_tests {
    use super::*;
    use std::cell::Cell;
    const GOOD: Binding = Ok((19, 27));
    #[test]
    fn exact_cg_first_and_system_required() {
        let n = Cell::new(0);
        assert_eq!(
            ordered_focus(
                || Some(19),
                |_| {
                    n.set(n.get() + 1);
                    GOOD
                },
                |_| {
                    assert_eq!(n.get(), 1);
                    GOOD
                },
                || Duration::ZERO
            ),
            GOOD
        );
        assert_eq!(n.get(), 2);
        for bad in [
            Err("ax_app_cannot_complete"),
            Err("window_empty"),
            Err("wrong_type"),
            Err("cg_owner_mismatch"),
            Ok((19, 0)),
            Ok((20, 27)),
            Ok((19, 28)),
        ] {
            assert!(ordered_focus(|| Some(19), |_| GOOD, |_| bad, || Duration::ZERO).is_err());
        }
        for bad in [
            Err("cg_unavailable"),
            Err("cg_owner_mismatch"),
            Ok((19, 0)),
            Ok((21, 27)),
        ] {
            assert!(
                ordered_focus(
                    || Some(19),
                    |_| bad,
                    |_| panic!("system before CG proof"),
                    || Duration::ZERO
                )
                .is_err()
            );
        }
    }
    #[test]
    fn rejects_switch_recovery_and_late_samples() {
        for i in 0..4 {
            for lost in [None, Some(0), Some(28)] {
                let mut seq = [Some(19); 4];
                seq[i] = lost;
                let mut iter = seq.into_iter();
                assert!(
                    ordered_focus(
                        || iter.next().unwrap(),
                        |_| GOOD,
                        |_| GOOD,
                        || Duration::ZERO
                    )
                    .is_err()
                );
            }
        }
        for lost in [Err("owner_unavailable"), Ok((19, 28)), Ok((20, 27))] {
            let mut iter = [GOOD, lost].into_iter();
            assert_eq!(
                ordered_focus(
                    || Some(19),
                    |_| iter.next().unwrap(),
                    |_| GOOD,
                    || Duration::ZERO
                )
                .unwrap_err(),
                lost.err().unwrap_or("window_takeover")
            );
        }
        for i in 0..3 {
            let n = Cell::new(0);
            assert_eq!(
                ordered_focus(
                    || Some(19),
                    |_| GOOD,
                    |_| GOOD,
                    || {
                        let idx = n.get();
                        n.set(idx + 1);
                        if idx >= i {
                            FOCUS_BUDGET
                        } else {
                            Duration::ZERO
                        }
                    }
                ),
                Err("focus_stale")
            );
        }
    }
}

#[derive(Debug, Default)]
pub struct MacOsPlatformDriver;

impl MacOsPlatformDriver {
    pub fn new() -> Self {
        Self
    }

    #[cfg(all(debug_assertions, target_os = "macos"))]
    pub(crate) fn p0_thread_flags() -> (bool, bool) {
        unsafe extern "C" {
            fn pthread_main_np() -> i32;
            fn CFRunLoopCopyCurrentMode(loop_ref: sys::CFRunLoopRef) -> sys::CFStringRef;
        }
        // SAFETY: inspect only whether a mode is active, never enter a run loop.
        unsafe {
            let current = sys::CFRunLoopGetCurrent();
            let active = !current.is_null()
                && sys::CfOwned::new(CFRunLoopCopyCurrentMode(current)).is_some();
            (pthread_main_np() != 0, active)
        }
    }

    // The root stdio future stays on Tokio's entry thread. Compare its
    // synchronous sample with the existing worker-thread focus_identity.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    pub(crate) fn p0_focus_sample() -> (Option<i32>, Result<(i32, u32), &'static str>) {
        // SAFETY: only read the current workspace PID.
        let workspace = unsafe { sys::skyglide_frontmost_pid() };
        (
            (workspace > 0).then_some(workspace),
            sys::checked_focus(Instant::now()),
        )
    }

    /// Read only this process's AX trust. Never request access or probe capture.
    pub fn accessibility_trusted() -> bool {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: the system's no-argument query takes no prompt options.
            unsafe { sys::AXIsProcessTrusted() }
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use super::*;
    use std::ffi::c_void;

    pub type CFTypeRef = *const c_void;
    pub type CFStringRef = *const c_void;
    pub type CFArrayRef = *const c_void;
    pub type CFDictionaryRef = *const c_void;
    pub type CFBooleanRef = *const c_void;
    pub type CFNumberRef = *const c_void;
    pub type CFRunLoopRef = *const c_void;
    pub type CFRunLoopSourceRef = *const c_void;
    pub type CFTypeID = usize;
    pub type CFIndex = isize;
    pub type AXUIElementRef = *const c_void;
    pub type AXObserverRef = *const c_void;
    pub type CGEventRef = *const c_void;
    pub type AXError = i32;

    pub const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    pub const K_CF_NUMBER_SINT32_TYPE: i32 = 3;
    pub const K_CF_NUMBER_SINT64_TYPE: i32 = 4;
    pub const K_CF_NUMBER_FLOAT64_TYPE: i32 = 6;
    pub const K_AX_VALUE_CGPOINT_TYPE: i32 = 1;
    pub const K_AX_VALUE_CGSIZE_TYPE: i32 = 2;

    pub const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
    pub const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;

    pub const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    pub const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
    pub const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    pub const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
    pub const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
    pub const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;

    pub const K_CG_MOUSE_BUTTON_LEFT: u32 = 0;
    pub const K_CG_MOUSE_BUTTON_RIGHT: u32 = 1;
    pub const K_CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;
    pub const K_CG_HID_EVENT_TAP: u32 = 0;
    pub const K_CG_SCROLL_EVENT_UNIT_LINE: u32 = 1;
    pub const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM: u32 = 1;

    pub const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
    pub const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
    pub const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
    pub const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct CGPoint {
        pub x: f64,
        pub y: f64,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct CGSize {
        pub width: f64,
        pub height: f64,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct CGRect {
        pub origin: CGPoint,
        pub size: CGSize,
    }

    pub type AXObserverCallback = unsafe extern "C" fn(
        observer: AXObserverRef,
        element: AXUIElementRef,
        notification: CFStringRef,
        refcon: *mut c_void,
    );

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub static kCFRunLoopDefaultMode: CFStringRef;
        pub static kCFBooleanTrue: CFBooleanRef;

        pub fn CFRelease(cf: CFTypeRef);
        pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        pub fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
        fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
        pub fn CFStringGetTypeID() -> CFTypeID;
        pub fn CFNumberGetTypeID() -> CFTypeID;
        pub fn CFBooleanGetTypeID() -> CFTypeID;
        pub fn CFArrayGetTypeID() -> CFTypeID;
        pub fn CFDictionaryGetTypeID() -> CFTypeID;
        pub fn CFURLGetTypeID() -> CFTypeID;
        pub fn CFURLGetString(an_url: CFTypeRef) -> CFStringRef;

        pub fn CFStringCreateWithBytes(
            alloc: CFTypeRef,
            bytes: *const u8,
            num_bytes: CFIndex,
            encoding: u32,
            is_external_representation: bool,
        ) -> CFStringRef;
        pub fn CFStringGetLength(the_string: CFStringRef) -> CFIndex;
        pub fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: u32) -> CFIndex;
        pub fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut u8,
            buffer_size: CFIndex,
            encoding: u32,
        ) -> bool;

        pub fn CFBooleanGetValue(boolean: CFBooleanRef) -> bool;
        pub fn CFNumberGetValue(number: CFNumberRef, the_type: i32, value_ptr: *mut c_void)
        -> bool;

        pub fn CFArrayGetCount(the_array: CFArrayRef) -> CFIndex;
        pub fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: CFIndex) -> CFTypeRef;
        pub fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;

        pub fn CFRunLoopGetCurrent() -> CFRunLoopRef;
        pub fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
        pub fn CFRunLoopRunInMode(
            mode: CFStringRef,
            seconds: f64,
            return_after_source_handled: bool,
        ) -> i32;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        pub fn AXIsProcessTrusted() -> bool;
        pub fn AXUIElementGetTypeID() -> CFTypeID;
        pub fn AXUIElementCreateSystemWide() -> AXUIElementRef;
        pub fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        pub fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> AXError;
        pub fn AXUIElementCopyElementAtPosition(
            application: AXUIElementRef,
            x: f32,
            y: f32,
            element: *mut AXUIElementRef,
        ) -> AXError;
        pub fn AXUIElementCopyAttributeValue(
            element: AXUIElementRef,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> AXError;
        pub fn AXUIElementSetAttributeValue(
            element: AXUIElementRef,
            attribute: CFStringRef,
            value: CFTypeRef,
        ) -> AXError;
        pub fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef) -> AXError;
        pub fn AXUIElementCopyActionNames(
            element: AXUIElementRef,
            names: *mut CFArrayRef,
        ) -> AXError;
        pub fn AXUIElementSetMessagingTimeout(
            element: AXUIElementRef,
            timeout_in_seconds: f32,
        ) -> AXError;
        pub fn AXValueGetTypeID() -> CFTypeID;
        pub fn AXValueGetValue(value: CFTypeRef, the_type: i32, value_ptr: *mut c_void) -> bool;
        pub fn AXObserverCreate(
            application: i32,
            callback: AXObserverCallback,
            out_observer: *mut AXObserverRef,
        ) -> AXError;
        pub fn AXObserverAddNotification(
            observer: AXObserverRef,
            element: AXUIElementRef,
            notification: CFStringRef,
            refcon: *mut c_void,
        ) -> AXError;
        pub fn AXObserverGetRunLoopSource(observer: AXObserverRef) -> CFRunLoopSourceRef;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        pub fn CGMainDisplayID() -> u32;
        pub fn CGDisplayBounds(display: u32) -> CGRect;
        pub fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
        pub fn CGEventCreate(source: *const c_void) -> CGEventRef;
        pub fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
        pub fn CGEventSetLocation(event: CGEventRef, location: CGPoint);
        pub fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            mouse_cursor_position: CGPoint,
            mouse_button: u32,
        ) -> CGEventRef;
        pub fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
        pub fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            virtual_key: u16,
            key_down: bool,
        ) -> CGEventRef;
        pub fn CGEventSetFlags(event: CGEventRef, flags: u64);
        pub fn CGEventKeyboardSetUnicodeString(
            event: CGEventRef,
            string_length: usize,
            unicode_string: *const u16,
        );
        pub fn CGEventCreateScrollWheelEvent(
            source: *const c_void,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
            ...
        ) -> CGEventRef;
        pub fn CGEventPost(tap: u32, event: CGEventRef);
        pub fn CGEventPostToPid(pid: i32, event: CGEventRef);
        pub fn CGEventSourceSecondsSinceLastEventType(state_id: u32, event_type: u32) -> f64;
    }

    /// RAII wrapper for owned CoreFoundation references.
    pub struct CfOwned(pub CFTypeRef);

    impl CfOwned {
        pub fn new(ptr: CFTypeRef) -> Option<Self> {
            if ptr.is_null() { None } else { Some(Self(ptr)) }
        }

        pub fn retain(ptr: CFTypeRef) -> Option<Self> {
            if ptr.is_null() {
                None
            } else {
                // SAFETY: Non-null CFTypeRef retained before wrapping.
                unsafe {
                    CFRetain(ptr);
                }
                Some(Self(ptr))
            }
        }
    }

    impl Drop for CfOwned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Owned CFTypeRef released exactly once.
                unsafe {
                    CFRelease(self.0);
                }
            }
        }
    }

    pub fn cf_string(s: &str) -> CfOwned {
        // SAFETY: Valid UTF-8 byte slice passed to CFStringCreateWithBytes.
        let ptr = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                s.as_ptr(),
                s.len() as CFIndex,
                K_CF_STRING_ENCODING_UTF8,
                false,
            )
        };
        CfOwned::new(ptr).expect("CFStringCreateWithBytes returned null")
    }

    pub fn cf_to_string(ptr: CFTypeRef) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: Check CFTypeID before reading string bytes.
        unsafe {
            if CFGetTypeID(ptr) != CFStringGetTypeID() {
                return None;
            }
            let len = CFStringGetLength(ptr);
            let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 1;
            if max_size <= 0 {
                return Some(String::new());
            }
            let mut buf = vec![0u8; max_size as usize];
            if CFStringGetCString(ptr, buf.as_mut_ptr(), max_size, K_CF_STRING_ENCODING_UTF8) {
                let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                buf.truncate(nul);
                String::from_utf8(buf).ok()
            } else {
                None
            }
        }
    }

    pub fn cf_to_i32(ptr: CFTypeRef) -> Option<i32> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: Verify CFNumber type before reading.
        unsafe {
            if CFGetTypeID(ptr) != CFNumberGetTypeID() {
                return None;
            }
            let mut out: i32 = 0;
            if CFNumberGetValue(
                ptr,
                K_CF_NUMBER_SINT32_TYPE,
                (&mut out as *mut i32).cast::<c_void>(),
            ) {
                Some(out)
            } else {
                None
            }
        }
    }

    pub fn cf_to_i64(ptr: CFTypeRef) -> Option<i64> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: Verify CFNumber type before reading.
        unsafe {
            if CFGetTypeID(ptr) != CFNumberGetTypeID() {
                return None;
            }
            let mut out: i64 = 0;
            if CFNumberGetValue(
                ptr,
                K_CF_NUMBER_SINT64_TYPE,
                (&mut out as *mut i64).cast::<c_void>(),
            ) {
                Some(out)
            } else {
                None
            }
        }
    }

    pub fn cf_to_f64(ptr: CFTypeRef) -> Option<f64> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: Verify CFNumber type before reading.
        unsafe {
            if CFGetTypeID(ptr) != CFNumberGetTypeID() {
                return None;
            }
            let mut out: f64 = 0.0;
            if CFNumberGetValue(
                ptr,
                K_CF_NUMBER_FLOAT64_TYPE,
                (&mut out as *mut f64).cast::<c_void>(),
            ) {
                Some(out)
            } else {
                None
            }
        }
    }

    pub fn cf_to_bool(ptr: CFTypeRef) -> Option<bool> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: Verify CFBoolean type before reading.
        unsafe {
            if CFGetTypeID(ptr) != CFBooleanGetTypeID() {
                return None;
            }
            Some(CFBooleanGetValue(ptr))
        }
    }

    pub fn dict_get(dict: CFDictionaryRef, key: &str) -> CFTypeRef {
        if dict.is_null() {
            return std::ptr::null();
        }
        let k = cf_string(key);
        // SAFETY: Valid dictionary and CFString key.
        unsafe { CFDictionaryGetValue(dict, k.0) }
    }

    pub fn ax_copy_attr(elem: AXUIElementRef, attr: &str) -> Option<CfOwned> {
        let attr_cf = cf_string(attr);
        let mut out: CFTypeRef = std::ptr::null();
        // SAFETY: Valid AXUIElementRef and CFStringRef.
        let err = unsafe { AXUIElementCopyAttributeValue(elem, attr_cf.0, &mut out) };
        if err == 0 { CfOwned::new(out) } else { None }
    }

    pub fn ax_attr_string(elem: AXUIElementRef, attr: &str) -> Option<String> {
        let val = ax_copy_attr(elem, attr)?;
        if let Some(s) = cf_to_string(val.0) {
            return Some(s);
        }
        // Handle CFURLRef (e.g. AXURL on AXWebArea in Chrome/Safari/Arc/Edge)
        // SAFETY: Check CFURL type ID before calling CFURLGetString (borrowed Get rule).
        unsafe {
            if !val.0.is_null() && CFGetTypeID(val.0) == CFURLGetTypeID() {
                let url_cf_str = CFURLGetString(val.0);
                if let Some(s) = cf_to_string(url_cf_str) {
                    return Some(s);
                }
            }
        }
        if let Some(b) = cf_to_bool(val.0) {
            return Some(if b { "1" } else { "0" }.to_string());
        }
        if let Some(i) = cf_to_i64(val.0) {
            return Some(i.to_string());
        }
        if let Some(f) = cf_to_f64(val.0) {
            return Some(format!("{f}"));
        }
        None
    }

    /// Cheaply extracts the active tab URL from a browser window's `AXWebArea` (`AXURL` /
    /// `AXDocument`) or `AXWindow` (`AXDocument` / `AXURL`). Never performs an extra tree crawl.
    pub fn extract_browser_url_macos(
        win_elem: AXUIElementRef,
        web_areas: &[(String, CfOwned)],
    ) -> Option<String> {
        for (_, wa) in web_areas {
            for attr in ["AXURL", "AXDocument"] {
                if let Some(raw) = ax_attr_string(wa.0, attr)
                    && let Some(url) = normalize_browser_url_candidate(&raw)
                {
                    return Some(url);
                }
            }
        }
        for attr in ["AXDocument", "AXURL"] {
            if let Some(raw) = ax_attr_string(win_elem, attr)
                && let Some(url) = normalize_browser_url_candidate(&raw)
            {
                return Some(url);
            }
        }
        None
    }

    pub fn ax_attr_bool(elem: AXUIElementRef, attr: &str) -> Option<bool> {
        let val = ax_copy_attr(elem, attr)?;
        cf_to_bool(val.0)
    }

    pub fn ax_attr_rect(elem: AXUIElementRef) -> Option<Rect> {
        let pos_val = ax_copy_attr(elem, "AXPosition")?;
        let size_val = ax_copy_attr(elem, "AXSize")?;
        // SAFETY: Verify AXValue type IDs before unpacking CGPoint / CGSize.
        unsafe {
            let ax_val_tid = AXValueGetTypeID();
            if CFGetTypeID(pos_val.0) != ax_val_tid || CFGetTypeID(size_val.0) != ax_val_tid {
                return None;
            }
            let mut pt = CGPoint::default();
            let mut sz = CGSize::default();
            let ok1 = AXValueGetValue(
                pos_val.0,
                K_AX_VALUE_CGPOINT_TYPE,
                (&mut pt as *mut CGPoint).cast::<c_void>(),
            );
            let ok2 = AXValueGetValue(
                size_val.0,
                K_AX_VALUE_CGSIZE_TYPE,
                (&mut sz as *mut CGSize).cast::<c_void>(),
            );
            if ok1 && ok2 {
                Some(Rect {
                    x: pt.x,
                    y: pt.y,
                    width: sz.width,
                    height: sz.height,
                })
            } else {
                None
            }
        }
    }

    pub fn ax_actions(elem: AXUIElementRef) -> Vec<String> {
        let mut arr: CFArrayRef = std::ptr::null();
        // SAFETY: Copy action names CFArray.
        let err = unsafe { AXUIElementCopyActionNames(elem, &mut arr) };
        if err != 0 || arr.is_null() {
            return Vec::new();
        }
        let owned = CfOwned(arr);
        let mut out = Vec::new();
        // SAFETY: Iterate CFArray within bounds.
        unsafe {
            let count = CFArrayGetCount(owned.0);
            for idx in 0..count {
                let item = CFArrayGetValueAtIndex(owned.0, idx);
                if let Some(name) = cf_to_string(item) {
                    out.push(name);
                }
            }
        }
        out
    }

    pub fn ax_children(elem: AXUIElementRef, attr: &str) -> Vec<CfOwned> {
        let Some(arr) = ax_copy_attr(elem, attr) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // SAFETY: Validate CFArray type before iterating elements.
        unsafe {
            if CFGetTypeID(arr.0) != CFArrayGetTypeID() {
                return out;
            }
            let ax_tid = AXUIElementGetTypeID();
            let count = CFArrayGetCount(arr.0);
            for idx in 0..count {
                let child = CFArrayGetValueAtIndex(arr.0, idx);
                if !child.is_null()
                    && CFGetTypeID(child) == ax_tid
                    && let Some(retained) = CfOwned::retain(child)
                {
                    out.push(retained);
                }
            }
        }
        out
    }

    /// Best-effort Chromium / Electron Accessibility unlock (`AXManualAccessibility` &
    /// `AXEnhancedUserInterface`). Silently ignores unsupported/non-fatal errors so native
    /// AppKit apps are unaffected while Chrome, Arc, Edge, VS Code, and Orca expose full trees.
    pub fn enable_manual_accessibility(app_elem: AXUIElementRef) {
        if app_elem.is_null() {
            return;
        }
        for attr_name in ["AXManualAccessibility", "AXEnhancedUserInterface"] {
            let attr = cf_string(attr_name);
            // SAFETY: Valid AXUIElementRef, CFStringRef, and global kCFBooleanTrue constant.
            unsafe {
                let _ = AXUIElementSetAttributeValue(app_elem, attr.0, kCFBooleanTrue);
            }
        }
    }

    pub fn create_ax_application(pid: i32) -> Option<CfOwned> {
        // SAFETY: Create application AXUIElement for pid and unlock Chromium/Electron AX trees.
        let app_elem = unsafe { CfOwned::new(AXUIElementCreateApplication(pid)) }?;
        enable_manual_accessibility(app_elem.0);
        Some(app_elem)
    }

    fn incomplete_focus_query(key: &str) -> &'static str {
        match key {
            "AXFocusedApplication" => "ax_app_cannot_complete",
            "AXFocusedWindow" => "ax_window_cannot_complete",
            _ => "ax_cannot_complete",
        }
    }

    #[cfg(all(test, debug_assertions))]
    #[test]
    fn incomplete_focus_queries_retain_the_failed_stage() {
        assert_eq!(
            incomplete_focus_query("AXFocusedApplication"),
            "ax_app_cannot_complete"
        );
        assert_eq!(
            incomplete_focus_query("AXFocusedWindow"),
            "ax_window_cannot_complete"
        );
        assert_eq!(incomplete_focus_query("other"), "ax_cannot_complete");
    }

    pub(super) fn checked_focus(start: Instant) -> Binding {
        ordered_focus(
            || {
                if !MacOsPlatformDriver::accessibility_trusted() {
                    return None;
                }
                // SAFETY: only query the current foreground PID.
                let pid = unsafe { skyglide_frontmost_pid() };
                (pid > 0).then_some(pid)
            },
            |pid| read_focus(pid, false),
            |pid| read_focus(pid, true),
            || start.elapsed(),
        )
    }

    pub(super) fn read_focus(expected: i32, system_wide: bool) -> Binding {
        // Do not enable enhanced accessibility or read titles on the foreground app.
        fn element(
            parent: &CfOwned,
            key: &str,
            empty: &'static str,
            failed: &'static str,
        ) -> Result<CfOwned, &'static str> {
            let name = cf_string(key);
            let mut value = std::ptr::null();
            // SAFETY: parent and key remain retained during the copy.
            let err = unsafe { AXUIElementCopyAttributeValue(parent.0, name.0, &mut value) };
            match err {
                -25212 => return Err(empty),
                -25211 => return Err("ax_disabled"),
                -25204 => return Err(incomplete_focus_query(key)),
                -25205 => {
                    return Err(if key == "AXFocusedWindow" {
                        "window_unsupported"
                    } else {
                        "app_unsupported"
                    });
                }
                0 => (),
                _ => return Err(failed),
            }
            let elem = CfOwned::new(value).ok_or(empty)?;
            // SAFETY: non-null retained CF value.
            if unsafe { CFGetTypeID(elem.0) != AXUIElementGetTypeID() } {
                return Err(failed);
            }
            Ok(elem)
        }
        // SAFETY: retained results checked before use. No UI mutations.
        unsafe {
            let app = if !system_wide {
                let pid = expected;
                // Never enable AXManualAccessibility or inspect any window content.
                if pid <= 0 {
                    return Err("pid_unavailable");
                }
                CfOwned::new(AXUIElementCreateApplication(pid)).ok_or("app_empty")?
            } else {
                let system =
                    CfOwned::new(AXUIElementCreateSystemWide()).ok_or("system_unavailable")?;
                element(&system, "AXFocusedApplication", "app_empty", "app_query")?
            };
            let mut pid = 0;
            if AXUIElementGetPid(app.0, &mut pid) != 0 || pid <= 0 {
                return Err("pid_unavailable");
            }
            if pid != expected {
                return Err("pid_mismatch");
            }
            let win = element(&app, "AXFocusedWindow", "window_empty", "window_query")?;
            let mut owner = 0;
            if AXUIElementGetPid(win.0, &mut owner) != 0 || owner <= 0 {
                return Err("owner_unavailable");
            }
            if owner != pid {
                return Err("owner_mismatch");
            }
            let id = browser_window_id(win.0)
                .filter(|&id| id != 0)
                .ok_or("window_id_unavailable")?;
            // kCGWindowListOptionIncludingWindow only asks for the measured ID.
            let arr =
                CfOwned::new(CGWindowListCopyWindowInfo(1 << 3, id)).ok_or("cg_unavailable")?;
            if CFGetTypeID(arr.0) != CFArrayGetTypeID() || CFArrayGetCount(arr.0) != 1 {
                return Err("cg_window_missing");
            }
            let row = CFArrayGetValueAtIndex(arr.0, 0);
            if row.is_null() || CFGetTypeID(row) != CFDictionaryGetTypeID() {
                return Err("cg_unavailable");
            }
            if cf_to_i32(dict_get(row, "kCGWindowOwnerPID")) != Some(pid) {
                return Err("cg_owner_mismatch");
            }
            if cf_to_i64(dict_get(row, "kCGWindowNumber")) != Some(i64::from(id)) {
                return Err("cg_window_mismatch");
            }
            Ok((pid, id))
        }
    }

    pub fn focused_app_pid() -> Option<i32> {
        // SAFETY: Create system-wide AXUIElement and query focused application.
        let sys_elem = unsafe { CfOwned::new(AXUIElementCreateSystemWide()) }?;
        let app_elem = ax_copy_attr(sys_elem.0, "AXFocusedApplication")?;
        let mut pid: i32 = 0;
        let err = unsafe { AXUIElementGetPid(app_elem.0, &mut pid) };
        if err == 0 && pid > 0 { Some(pid) } else { None }
    }

    pub fn primary_display_bounds() -> Rect {
        // SAFETY: Pure CoreGraphics query for main display bounds.
        let r = unsafe { CGDisplayBounds(CGMainDisplayID()) };
        if r.size.width > 10.0 && r.size.height > 10.0 {
            Rect {
                x: r.origin.x,
                y: r.origin.y,
                width: r.size.width,
                height: r.size.height,
            }
        } else {
            Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            }
        }
    }

    /// Locate a running macOS process PID by exact owner name (across all window layers,
    /// including Dock, Finder, SystemUIServer), with `pgrep -x` fallback.
    pub fn find_pid_by_owner_name(target_owner: &str) -> Option<i32> {
        let needle = target_owner.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return None;
        }
        let arr_ptr = unsafe { CGWindowListCopyWindowInfo(0, 0) };
        if let Some(arr) = CfOwned::new(arr_ptr) {
            unsafe {
                if CFGetTypeID(arr.0) == CFArrayGetTypeID() {
                    let count = CFArrayGetCount(arr.0);
                    for idx in 0..count {
                        let dict = CFArrayGetValueAtIndex(arr.0, idx);
                        if dict.is_null() || CFGetTypeID(dict) != CFDictionaryGetTypeID() {
                            continue;
                        }
                        let owner =
                            cf_to_string(dict_get(dict, "kCGWindowOwnerName")).unwrap_or_default();
                        if owner.to_ascii_lowercase() == needle
                            && let Some(pid) = cf_to_i32(dict_get(dict, "kCGWindowOwnerPID"))
                            && pid > 0
                        {
                            return Some(pid);
                        }
                    }
                }
            }
        }
        // Fallback to pgrep -x
        let out = std::process::Command::new("/usr/bin/pgrep")
            .arg("-x")
            .arg(target_owner)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|line| line.trim().parse::<i32>().ok())
            .filter(|&pid| pid > 0)
    }

    pub fn find_owner_name_by_pid(target_pid: i32) -> Option<String> {
        let arr_ptr = unsafe { CGWindowListCopyWindowInfo(0, 0) };
        if let Some(arr) = CfOwned::new(arr_ptr) {
            unsafe {
                if CFGetTypeID(arr.0) == CFArrayGetTypeID() {
                    let count = CFArrayGetCount(arr.0);
                    for idx in 0..count {
                        let dict = CFArrayGetValueAtIndex(arr.0, idx);
                        if dict.is_null() || CFGetTypeID(dict) != CFDictionaryGetTypeID() {
                            continue;
                        }
                        if cf_to_i32(dict_get(dict, "kCGWindowOwnerPID")) == Some(target_pid)
                            && let Some(owner) = cf_to_string(dict_get(dict, "kCGWindowOwnerName"))
                            && !owner.is_empty()
                        {
                            return Some(owner);
                        }
                    }
                }
            }
        }
        None
    }

    unsafe extern "C" {
        pub fn skyglide_activate_app_pid(pid: i32) -> bool;
        pub fn skyglide_list_running_apps_json() -> *mut std::ffi::c_char;
        pub fn skyglide_vision_ocr_free_str(ptr: *mut std::ffi::c_char);
        pub fn skyglide_frontmost_pid() -> i32;
        fn skyglide_copy_bundle_id(pid: i32) -> *mut std::ffi::c_char;
        pub fn skyglide_restore_frontmost_pid(pid: i32) -> bool;
        pub fn skyglide_launch_background(
            app_or_bundle_or_path: *const std::ffi::c_char,
            url_nullable: *const std::ffi::c_char,
            args_json_nullable: *const std::ffi::c_char,
            new_instance: bool,
            out_pid: *mut i32,
            out_focus_preserved: *mut bool,
            out_error: *mut *mut std::ffi::c_char,
        ) -> bool;
        pub fn skyglide_bg_free_str(ptr: *mut std::ffi::c_char);
    }

    pub fn is_pressable_ancestor_role(role: &str) -> bool {
        matches!(
            role,
            "AXLink"
                | "AXButton"
                | "AXMenuItem"
                | "AXCheckBox"
                | "AXRadioButton"
                | "AXTab"
                | "AXGroup"
                | "AXPopUpButton"
                | "AXDisclosureTriangle"
                | "AXCell"
                | "AXMenuButton"
        )
    }

    pub fn perform_ax_press_or_ancestor(elem: CfOwned) -> Result<String, PlatformError> {
        let press = cf_string("AXPress");
        let confirm = cf_string("AXConfirm");
        let role0 = ax_attr_string(elem.0, "AXRole").unwrap_or_default();
        let actions0 = ax_actions(elem.0);
        let has_press0 = actions0.iter().any(|a| a == "AXPress" || a == "AXConfirm");

        if role0 != "AXStaticText" && has_press0 {
            let err = unsafe { AXUIElementPerformAction(elem.0, press.0) };
            if err == 0 {
                return Ok("ax_press".to_string());
            }
            let err2 = unsafe { AXUIElementPerformAction(elem.0, confirm.0) };
            if err2 == 0 {
                return Ok("ax_confirm".to_string());
            }
        }

        // Walk up 1-4 AXParent ancestors to find a pressable interactive wrapper
        // (common in Chromium/React DOMs where text spans sit inside AXLink/AXButton).
        let mut cur_ptr = elem.0;
        let mut held_ancestors: Vec<CfOwned> = Vec::with_capacity(4);
        for hop in 1..=4 {
            let Some(parent) = ax_copy_attr(cur_ptr, "AXParent") else {
                break;
            };
            let p_role = ax_attr_string(parent.0, "AXRole").unwrap_or_default();
            if matches!(p_role.as_str(), "AXWindow" | "AXApplication" | "AXWebArea") {
                break;
            }
            let p_actions = ax_actions(parent.0);
            let p_has_press = p_actions.iter().any(|a| a == "AXPress" || a == "AXConfirm");
            if is_pressable_ancestor_role(&p_role) && p_has_press {
                let err = unsafe { AXUIElementPerformAction(parent.0, press.0) };
                if err == 0 {
                    return Ok(format!("ax_press_ancestor({p_role},hop={hop})"));
                }
                let err2 = unsafe { AXUIElementPerformAction(parent.0, confirm.0) };
                if err2 == 0 {
                    return Ok(format!("ax_confirm_ancestor({p_role},hop={hop})"));
                }
            }
            cur_ptr = parent.0;
            held_ancestors.push(parent);
        }

        // Last resort: try AXPress/AXConfirm directly on original element even if not advertised
        let err = unsafe { AXUIElementPerformAction(elem.0, press.0) };
        if err == 0 {
            return Ok("ax_press".to_string());
        }
        let err2 = unsafe { AXUIElementPerformAction(elem.0, confirm.0) };
        if err2 == 0 {
            return Ok("ax_confirm".to_string());
        }
        Err(PlatformError::ActionFailed(format!(
            "AXPress/AXConfirm failed on {role0} and ancestors ({err}/{err2})"
        )))
    }

    #[derive(Debug, Clone, serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RunningAppEntry {
        pub pid: i32,
        pub name: String,
        pub bundle_id: String,
    }

    pub fn list_running_apps_nsworkspace() -> Vec<RunningAppEntry> {
        let ptr = unsafe { skyglide_list_running_apps_json() };
        if ptr.is_null() {
            return Vec::new();
        }
        let s = unsafe { std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned() };
        unsafe {
            skyglide_vision_ocr_free_str(ptr);
        }
        serde_json::from_str::<Vec<RunningAppEntry>>(&s).unwrap_or_default()
    }

    pub fn is_excluded_system_window(app_name: &str) -> bool {
        let lower = app_name.trim().to_ascii_lowercase();
        matches!(
            lower.as_str(),
            "skyglideoverlay"
                | "skyglide overlay"
                | "window server"
                | "wallpaper"
                | "cursoruiviewservice"
                | "textinputmenuagent"
                | "autofill"
        )
    }

    pub fn list_status_bar_extra_pids() -> Vec<(i32, String)> {
        let running = list_running_apps_nsworkspace();
        let mut priority: Vec<(i32, String)> = Vec::new();
        let mut others: Vec<(i32, String)> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for app in running {
            if app.pid <= 0 || !seen.insert(app.pid) {
                continue;
            }
            let bid = app.bundle_id.as_str();
            let name = if app.name.trim().is_empty() {
                bid.to_string()
            } else {
                app.name.clone()
            };
            if matches!(
                bid,
                "com.apple.MenuBarAgent"
                    | "com.apple.controlcenter"
                    | "com.apple.systemuiserver"
                    | "com.apple.campo"
                    | "com.apple.TextInputMenuAgent"
            ) {
                priority.push((app.pid, name));
            } else if !bid.starts_with("com.apple.")
                || bid.contains("Menu")
                || bid.contains("Status")
            {
                others.push((app.pid, name));
            }
        }
        priority.extend(others);
        priority
    }

    /// Recursively collects `AXMenuBarItem` entries from an `AXExtrasMenuBar` (piercing SwiftUI
    /// `AXGroup`/`AXHostingView` wrappers used by macOS `MenuBarAgent` / Control Center).
    pub fn collect_extras_menubar_items(
        elem: AXUIElementRef,
        path: String,
        owner_name: &str,
        depth: usize,
        out: &mut Vec<AxNode>,
    ) {
        if depth > 4 || out.len() >= 48 {
            return;
        }
        let role = ax_attr_string(elem, "AXRole").unwrap_or_default();
        if role == "AXMenuBarItem" {
            let title = ax_attr_string(elem, "AXTitle");
            let desc = ax_attr_string(elem, "AXDescription");
            let val = ax_attr_string(elem, "AXValue");
            let bounds = ax_attr_rect(elem);
            let actions = ax_actions(elem);
            let eff_title = desc
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| title.as_deref().filter(|s| !s.trim().is_empty()))
                .map(ToString::to_string)
                .unwrap_or_else(|| owner_name.to_string());
            let is_system_owner = matches!(
                owner_name,
                "MenuBarAgent"
                    | "Control Center"
                    | "ControlCenter"
                    | "控制中心"
                    | "SystemUIServer"
                    | "TextInputMenuAgent"
                    | "Siri"
            );
            let labeled = if is_system_owner
                || eff_title
                    .to_ascii_lowercase()
                    .contains(&owner_name.to_ascii_lowercase())
            {
                eff_title
            } else {
                format!("{owner_name}: {eff_title}")
            };
            out.push(AxNode {
                path,
                role,
                title: Some(labeled),
                label: desc,
                value: val,
                enabled: ax_attr_bool(elem, "AXEnabled").unwrap_or(true),
                bounds,
                actions,
                ..AxNode::default()
            });
            return;
        }
        for (idx, child) in ax_children(elem, "AXChildren").into_iter().enumerate() {
            collect_extras_menubar_items(
                child.0,
                format!("{path}.{idx}"),
                owner_name,
                depth + 1,
                out,
            );
        }
    }

    pub fn resolve_virtual_surface_window(
        surface: VirtualSurface,
    ) -> Result<(AppInfo, WindowInfo), PlatformError> {
        let screen = primary_display_bounds();
        match surface {
            VirtualSurface::Screen => {
                let app = AppInfo {
                    pid: 0,
                    name: "Screen".to_string(),
                    bundle_id: None,
                    is_active: true,
                };
                let win = WindowInfo {
                    window_id: 0,
                    pid: 0,
                    app_name: "Screen".to_string(),
                    title: format!("Full Screen ({:.0}x{:.0})", screen.width, screen.height),
                    bounds: screen,
                    is_on_screen: true,
                    is_focused: true,
                    window_layer: 0,
                    is_popup: false,
                    url: None,
                };
                Ok((app, win))
            }
            VirtualSurface::Dock => {
                let pid = find_pid_by_owner_name("Dock").ok_or_else(|| {
                    PlatformError::AppNotFound("Dock process not running".to_string())
                })?;
                let app = AppInfo {
                    pid,
                    name: "Dock".to_string(),
                    bundle_id: Some("com.apple.dock".to_string()),
                    is_active: focused_app_pid() == Some(pid),
                };
                let win = WindowInfo {
                    window_id: 0,
                    pid,
                    app_name: "Dock".to_string(),
                    title: "Dock".to_string(),
                    bounds: screen,
                    is_on_screen: true,
                    is_focused: false,
                    window_layer: 20,
                    is_popup: false,
                    url: None,
                };
                Ok((app, win))
            }
            VirtualSurface::Desktop => {
                let pid = find_pid_by_owner_name("Finder").ok_or_else(|| {
                    PlatformError::AppNotFound("Finder process not running".to_string())
                })?;
                let app = AppInfo {
                    pid,
                    name: "Desktop".to_string(),
                    bundle_id: Some("com.apple.finder".to_string()),
                    is_active: focused_app_pid() == Some(pid),
                };
                let win = WindowInfo {
                    window_id: 0,
                    pid,
                    app_name: "Desktop".to_string(),
                    title: "Desktop".to_string(),
                    bounds: screen,
                    is_on_screen: true,
                    is_focused: false,
                    window_layer: 0,
                    is_popup: false,
                    url: None,
                };
                Ok((app, win))
            }
            VirtualSurface::MenuBar => {
                let pid = focused_app_pid()
                    .or_else(|| find_pid_by_owner_name("SystemUIServer"))
                    .or_else(|| find_pid_by_owner_name("Finder"))
                    .unwrap_or_else(|| std::process::id() as i32);
                let app = AppInfo {
                    pid,
                    name: "MenuBar".to_string(),
                    bundle_id: None,
                    is_active: true,
                };
                let win = WindowInfo {
                    window_id: 0,
                    pid,
                    app_name: "MenuBar".to_string(),
                    title: "System MenuBar".to_string(),
                    bounds: Rect {
                        x: screen.x,
                        y: screen.y,
                        width: screen.width,
                        height: 38.0,
                    },
                    is_on_screen: true,
                    is_focused: true,
                    window_layer: 25,
                    is_popup: false,
                    url: None,
                };
                Ok((app, win))
            }
            VirtualSurface::ControlCenter => {
                let pid = find_pid_by_owner_name("Control Center")
                    .or_else(|| find_pid_by_owner_name("ControlCenter"))
                    .ok_or_else(|| {
                        PlatformError::AppNotFound("ControlCenter process not running".to_string())
                    })?;
                let app = AppInfo {
                    pid,
                    name: "ControlCenter".to_string(),
                    bundle_id: Some("com.apple.controlcenter".to_string()),
                    is_active: focused_app_pid() == Some(pid),
                };
                let win = WindowInfo {
                    window_id: 0,
                    pid,
                    app_name: "ControlCenter".to_string(),
                    title: "Control Center".to_string(),
                    bounds: screen,
                    is_on_screen: true,
                    is_focused: focused_app_pid() == Some(pid),
                    window_layer: 25,
                    is_popup: false,
                    url: None,
                };
                Ok((app, win))
            }
            VirtualSurface::NotificationCenter => {
                let pid = find_pid_by_owner_name("Notification Center")
                    .or_else(|| find_pid_by_owner_name("NotificationCenter"))
                    .ok_or_else(|| {
                        PlatformError::AppNotFound(
                            "NotificationCenter process not running".to_string(),
                        )
                    })?;
                let app = AppInfo {
                    pid,
                    name: "NotificationCenter".to_string(),
                    bundle_id: Some("com.apple.notificationcenterui".to_string()),
                    is_active: focused_app_pid() == Some(pid),
                };
                let win = WindowInfo {
                    window_id: 0,
                    pid,
                    app_name: "NotificationCenter".to_string(),
                    title: "Notification Center".to_string(),
                    bounds: screen,
                    is_on_screen: true,
                    is_focused: focused_app_pid() == Some(pid),
                    window_layer: 25,
                    is_popup: false,
                    url: None,
                };
                Ok((app, win))
            }
        }
    }

    pub fn list_windows_sync() -> Vec<WindowInfo> {
        let active_pid = focused_app_pid();
        let arr_ptr = unsafe {
            CGWindowListCopyWindowInfo(
                K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS,
                0,
            )
        };
        let Some(arr) = CfOwned::new(arr_ptr) else {
            return Vec::new();
        };
        let mut windows = Vec::new();
        // SAFETY: Iterate CGWindowListCopyWindowInfo array of CFDictionary entries.
        unsafe {
            if CFGetTypeID(arr.0) != CFArrayGetTypeID() {
                return windows;
            }
            let count = CFArrayGetCount(arr.0);
            for idx in 0..count {
                let dict = CFArrayGetValueAtIndex(arr.0, idx);
                if dict.is_null() || CFGetTypeID(dict) != CFDictionaryGetTypeID() {
                    continue;
                }
                let layer = cf_to_i32(dict_get(dict, "kCGWindowLayer")).unwrap_or(0);
                // Include regular windows (layer 0) and visible interactive popups/sheets/dialogs/
                // Chrome extension bubbles/context menus (layer 1..=105), filtering out screen savers,
                // overlays, menu bar strips, and tiny helper slivers.
                if !(0..=105).contains(&layer) {
                    continue;
                }
                let pid = cf_to_i32(dict_get(dict, "kCGWindowOwnerPID")).unwrap_or(0);
                let window_id = cf_to_i32(dict_get(dict, "kCGWindowNumber")).unwrap_or(0) as u32;
                let app_name =
                    cf_to_string(dict_get(dict, "kCGWindowOwnerName")).unwrap_or_default();
                if pid <= 0 || app_name.is_empty() || is_excluded_system_window(&app_name) {
                    continue;
                }
                let title = cf_to_string(dict_get(dict, "kCGWindowName")).unwrap_or_default();
                let is_on_screen =
                    cf_to_bool(dict_get(dict, "kCGWindowIsOnscreen")).unwrap_or(true);
                let bounds_dict = dict_get(dict, "kCGWindowBounds");
                let bounds = if !bounds_dict.is_null()
                    && CFGetTypeID(bounds_dict) == CFDictionaryGetTypeID()
                {
                    Rect {
                        x: cf_to_f64(dict_get(bounds_dict, "X")).unwrap_or(0.0),
                        y: cf_to_f64(dict_get(bounds_dict, "Y")).unwrap_or(0.0),
                        width: cf_to_f64(dict_get(bounds_dict, "Width")).unwrap_or(0.0),
                        height: cf_to_f64(dict_get(bounds_dict, "Height")).unwrap_or(0.0),
                    }
                } else {
                    Rect::default()
                };
                if bounds.width < 20.0 || bounds.height < 20.0 {
                    continue;
                }
                let is_popup = layer > 0;
                if is_popup {
                    // Filter out menu bar strip icons, Dock (EN/ZH) backing layers, and small helper slivers.
                    if app_name.eq_ignore_ascii_case("Dock")
                        || app_name == "程序坞"
                        || app_name.eq_ignore_ascii_case("WindowManager")
                        || (bounds.height <= 42.0 && bounds.y <= 5.0)
                        || (bounds.width < 80.0 || bounds.height < 50.0)
                    {
                        continue;
                    }
                    // SystemUIServer/ControlCenter/NotificationCenter idle background windows without visible panels
                    if matches!(
                        app_name.as_str(),
                        "SystemUIServer"
                            | "Control Center"
                            | "控制中心"
                            | "Notification Center"
                            | "通知中心"
                    ) && title.is_empty()
                        && bounds.width < 220.0
                    {
                        continue;
                    }
                }
                let is_focused = active_pid == Some(pid)
                    && !windows
                        .iter()
                        .any(|w: &WindowInfo| w.pid == pid && w.is_focused && !w.is_popup);
                windows.push(WindowInfo {
                    window_id,
                    pid,
                    app_name,
                    title,
                    bounds,
                    is_on_screen,
                    is_focused,
                    window_layer: layer,
                    is_popup,
                    url: None,
                });
            }
        }
        windows
    }

    pub fn bundle_for_pid(pid: i32) -> Option<String> {
        // SAFETY: the native helper copies the identifier for this PID alone.
        unsafe {
            let ptr = skyglide_copy_bundle_id(pid);
            if ptr.is_null() {
                return None;
            }
            let value = std::ffi::CStr::from_ptr(ptr)
                .to_str()
                .ok()
                .map(str::to_owned);
            skyglide_bg_free_str(ptr);
            value.filter(|s| !s.is_empty())
        }
    }

    pub fn resolve_app_and_window(
        selector: &TargetSelector,
    ) -> Result<(AppInfo, WindowInfo, usize), PlatformError> {
        if let Some(surface) = VirtualSurface::from_selector(selector) {
            let (app, win) = resolve_virtual_surface_window(surface)?;
            return Ok((app, win, 0));
        }

        let windows = list_windows_sync();
        let active_pid = focused_app_pid();

        if let Some((win, other_windows_count)) = select_best_window(&windows, selector) {
            let bundle_id = selector
                .bundle_id
                .as_ref()
                .and_then(|_| bundle_for_pid(win.pid));
            if selector.bundle_id != bundle_id {
                return Err(PlatformError::AppNotFound("target identity changed".into()));
            }
            let app = AppInfo {
                pid: win.pid,
                name: win.app_name.clone(),
                bundle_id,
                is_active: active_pid == Some(win.pid),
            };
            return Ok((app, win, other_windows_count));
        }

        if let Some(id) = selector.window_id.filter(|&id| id != 0) {
            return Err(PlatformError::WindowNotFound(format!(
                "window {id} is no longer available"
            )));
        }

        // If caller explicitly passed a PID without a layer-0 window (e.g. Dock, Finder desktop,
        // or background/minimized app), resolve gracefully instead of failing with window not found.
        if let Some(pid) = selector.pid {
            if find_pid_by_owner_name("Dock") == Some(pid) {
                let (app, win) = resolve_virtual_surface_window(VirtualSurface::Dock)?;
                return Ok((app, win, 0));
            }
            if let Some(owner) = find_owner_name_by_pid(pid) {
                if owner.eq_ignore_ascii_case("Finder") {
                    let (app, win) = resolve_virtual_surface_window(VirtualSurface::Desktop)?;
                    return Ok((app, win, 0));
                }
                let bounds = primary_display_bounds();
                let app = AppInfo {
                    pid,
                    name: owner.clone(),
                    bundle_id: None,
                    is_active: active_pid == Some(pid),
                };
                let win = WindowInfo {
                    window_id: 0,
                    pid,
                    app_name: owner.clone(),
                    title: owner,
                    bounds,
                    is_on_screen: true,
                    is_focused: active_pid == Some(pid),
                    window_layer: 0,
                    is_popup: false,
                    url: None,
                };
                return Ok((app, win, 0));
            }
        }

        Err(PlatformError::WindowNotFound(format!(
            "no matching on-screen window for app={:?} pid={:?} window={:?}",
            selector.app, selector.pid, selector.window
        )))
    }

    // Browser windows often have identical titles and geometry. Match their
    // WindowServer ID both while observing and when resolving the action path.
    // The private bridge is optional: never require it at load time.
    pub fn browser_window_id(window: AXUIElementRef) -> Option<u32> {
        if let Some(id) = ax_attr_string(window, "AXWindowNumber")
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| *v != 0)
        {
            return Some(id);
        }
        type Lookup = unsafe extern "C" fn(AXUIElementRef, *mut u32) -> AXError;
        static BRIDGE: OnceLock<Option<Lookup>> = OnceLock::new();
        unsafe extern "C" {
            fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
        }
        let lookup = (*BRIDGE.get_or_init(|| {
            // SAFETY: Darwin RTLD_DEFAULT is (void *)-2. ApplicationServices
            // stays loaded for the process lifetime. Check availability first.
            let symbol =
                unsafe { dlsym((-2isize) as *mut c_void, c"_AXUIElementGetWindow".as_ptr()) };
            if symbol.is_null() {
                None
            } else {
                // SAFETY: the symbol uses AXError(AXUIElementRef, CGWindowID *).
                Some(unsafe { std::mem::transmute::<*mut c_void, Lookup>(symbol) })
            }
        }))?;
        let mut id = 0;
        // SAFETY: the caller owns the AX window during this synchronous call.
        (unsafe { lookup(window, &mut id) } == 0 && id != 0).then_some(id)
    }

    pub fn find_ax_window_element(
        app_elem: AXUIElementRef,
        target: &WindowInfo,
    ) -> Option<CfOwned> {
        let windows = ax_children(app_elem, "AXWindows");
        #[cfg(debug_assertions)]
        if let Some(scope) = crate::engine::p0_stdio::scope() {
            if !scope.matches(target) {
                return None;
            }
            return windows
                .into_iter()
                .find(|w| browser_window_id(w.0) == Some(target.window_id));
        }
        if crate::engine::journal::managed() {
            return windows.into_iter().find(|w| {
                target.window_id != 0
                    && !target.is_popup
                    && browser_window_id(w.0) == Some(target.window_id)
            });
        }
        if target.window_id != 0 && !target.is_popup && is_browser_app(&target.app_name, None) {
            return windows
                .into_iter()
                .find(|w| browser_window_id(w.0) == Some(target.window_id));
        }
        if windows.is_empty() {
            return ax_copy_attr(app_elem, "AXFocusedWindow")
                .or_else(|| ax_copy_attr(app_elem, "AXMainWindow"));
        }
        // First try exact title + close bounds match.
        let mut best: Option<(f64, usize)> = None;
        for (idx, w) in windows.iter().enumerate() {
            let mut score = 0.0;
            if let Some(t) = ax_attr_string(w.0, "AXTitle")
                && !target.title.is_empty()
                && t == target.title
            {
                score += 100.0;
            }
            if let Some(rect) = ax_attr_rect(w.0) {
                let dist = (rect.x - target.bounds.x).abs()
                    + (rect.y - target.bounds.y).abs()
                    + (rect.width - target.bounds.width).abs()
                    + (rect.height - target.bounds.height).abs();
                score += (500.0 - dist).max(0.0) / 10.0;
            }
            if best.is_none_or(|(b, _)| score > b) {
                best = Some((score, idx));
            }
        }
        let chosen = best.map(|(_, i)| i).unwrap_or(0);
        windows.into_iter().nth(chosen)
    }

    pub struct AxWalkContext<'a> {
        pub window_bounds: Rect,
        pub max_depth: usize,
        pub kept_cap: usize,
        pub max_visited: usize,
        pub deadline: Instant,
        pub matcher: Option<&'a QueryMatcher>,
        pub skip_paths: &'a [String],
        pub visited: usize,
        pub kept: usize,
        pub truncated: bool,
    }

    pub fn find_web_areas_shallow(
        elem: AXUIElementRef,
        path: &str,
        depth: usize,
        visited: &mut usize,
        out: &mut Vec<(String, CfOwned)>,
    ) {
        if depth > 9 || *visited >= 80 || out.len() >= 4 {
            return;
        }
        *visited += 1;
        let role = ax_attr_string(elem, "AXRole").unwrap_or_default();
        if role == "AXWebArea" {
            if let Some(owned) = CfOwned::retain(elem) {
                out.push((path.to_string(), owned));
            }
            return;
        }
        if depth > 0
            && !matches!(
                role.as_str(),
                "AXWindow"
                    | "AXGroup"
                    | "AXSplitGroup"
                    | "AXScrollArea"
                    | "AXTabGroup"
                    | "AXGenericElement"
                    | "AXSection"
                    | "AXUnknown"
            )
        {
            return;
        }
        let raw_children = ax_children(elem, "AXChildren");
        for (idx, child) in raw_children.into_iter().enumerate() {
            if *visited >= 80 || out.len() >= 4 {
                break;
            }
            let child_path = format!("{path}.{idx}");
            find_web_areas_shallow(child.0, &child_path, depth + 1, visited, out);
        }
    }

    // Keep only the canonical public video ID, never URL parameters.
    pub fn video_link(elem: AXUIElementRef) -> Option<String> {
        let url = ax_attr_string(elem, "AXURL")?;
        let url = url.split(['?', '#']).next()?.trim_end_matches('/');
        let id = url.strip_prefix("https://www.douyin.com/video/")?;
        (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| url.to_owned())
    }

    pub fn walk_ax_node_smart(
        elem: AXUIElementRef,
        path: String,
        depth: usize,
        in_web_area: bool,
        ctx: &mut AxWalkContext<'_>,
    ) -> Vec<AxNode> {
        if ctx.skip_paths.iter().any(|p| p == &path) {
            return Vec::new();
        }
        if ctx.visited >= ctx.max_visited || ctx.kept >= ctx.kept_cap {
            ctx.truncated = true;
            return Vec::new();
        }
        if ctx.visited & 15 == 0 && Instant::now() >= ctx.deadline {
            ctx.truncated = true;
            return Vec::new();
        }
        ctx.visited += 1;

        let role = ax_attr_string(elem, "AXRole").unwrap_or_else(|| "AXUnknown".to_string());
        let now_in_web = in_web_area || role == "AXWebArea";
        let eff_max_depth = if now_in_web {
            ctx.max_depth.max(WEB_AREA_MAX_DEPTH)
        } else {
            ctx.max_depth
        };

        let bounds = ax_attr_rect(elem);
        if now_in_web && is_web_node_pruned_by_geometry(&role, bounds, ctx.window_bounds) {
            return Vec::new();
        }

        let title = ax_attr_string(elem, "AXTitle");
        let label = ax_attr_string(elem, "AXDescription");
        let placeholder = ax_attr_string(elem, "AXPlaceholderValue");

        // Never read raw value from secure password fields (check subrole on text fields first).
        let mut subrole_loaded = false;
        let mut subrole: Option<String> = None;
        let secure = if role == "AXSecureTextField" {
            true
        } else if role == "AXTextField" {
            subrole = ax_attr_string(elem, "AXSubrole");
            subrole_loaded = true;
            subrole.as_deref() == Some("AXSecureTextField")
        } else {
            false
        };
        let value = if secure {
            None
        } else if role == "AXLink" && now_in_web {
            video_link(elem).or_else(|| ax_attr_string(elem, "AXValue"))
        } else {
            ax_attr_string(elem, "AXValue")
        };

        let mut actions_loaded = false;
        let mut actions: Vec<String> = Vec::new();

        let emit_self = if let Some(matcher) = ctx.matcher {
            let short = crate::engine::snapshot::short_role_name(&role);
            let matched = matcher.matches_fields(
                short,
                title.as_deref(),
                label.as_deref(),
                value.as_deref(),
                placeholder.as_deref(),
            );
            if matched {
                if now_in_web {
                    actions = ax_actions(elem);
                    actions_loaded = true;
                    !is_transparent_web_wrapper(
                        &role,
                        title.as_deref(),
                        label.as_deref(),
                        value.as_deref(),
                        placeholder.as_deref(),
                        &actions,
                    )
                } else {
                    true
                }
            } else {
                false
            }
        } else if now_in_web {
            let has_text = [
                title.as_deref(),
                label.as_deref(),
                value.as_deref(),
                placeholder.as_deref(),
            ]
            .into_iter()
            .flatten()
            .any(|s| !s.trim().is_empty());
            let wrapper_role = matches!(
                role.as_str(),
                "AXGroup" | "AXGenericElement" | "AXSection" | "AXList" | "AXUnknown"
            );
            if wrapper_role && !has_text {
                actions = ax_actions(elem);
                actions_loaded = true;
                has_meaningful_web_action(&actions)
            } else {
                true
            }
        } else {
            true
        };

        let (enabled, focused, selected) = if emit_self {
            ctx.kept += 1;
            if !subrole_loaded {
                subrole = ax_attr_string(elem, "AXSubrole");
            }
            if !actions_loaded {
                actions = ax_actions(elem);
            }
            (
                ax_attr_bool(elem, "AXEnabled").unwrap_or(true),
                ax_attr_bool(elem, "AXFocused").unwrap_or(false),
                ax_attr_bool(elem, "AXSelected").unwrap_or(false),
            )
        } else {
            (true, false, false)
        };

        let mut children = Vec::new();
        let skip_children = now_in_web && role == "AXStaticText";
        if !skip_children
            && depth < eff_max_depth
            && ctx.kept < ctx.kept_cap
            && ctx.visited < ctx.max_visited
        {
            let raw_children = ax_children(elem, "AXChildren");
            for (idx, child) in raw_children.into_iter().enumerate() {
                if ctx.kept >= ctx.kept_cap || ctx.visited >= ctx.max_visited {
                    ctx.truncated = true;
                    break;
                }
                if ctx.visited & 15 == 0 && Instant::now() >= ctx.deadline {
                    ctx.truncated = true;
                    break;
                }
                let child_path = format!("{path}.{idx}");
                let sub = walk_ax_node_smart(child.0, child_path, depth + 1, now_in_web, ctx);
                children.extend(sub);
            }
        } else if !skip_children && depth >= eff_max_depth {
            ctx.truncated = true;
        }

        if emit_self {
            vec![AxNode {
                path,
                role,
                subrole,
                title,
                label,
                value,
                placeholder,
                enabled,
                focused,
                selected,
                secure,
                bounds,
                actions,
                children,
            }]
        } else {
            children
        }
    }

    pub fn walk_ax_node_with_options(
        elem: AXUIElementRef,
        path: String,
        depth: usize,
        window_bounds: Rect,
        options: &ObserveOptions,
        count: &mut usize,
        truncated: &mut bool,
    ) -> AxNode {
        let matcher = QueryMatcher::compile(options.query.as_deref());
        let max_visited = if matcher.is_some() {
            MAX_VISITED_WITH_QUERY
        } else {
            MAX_VISITED_NO_QUERY
        };
        let mut ctx = AxWalkContext {
            window_bounds,
            max_depth: options.max_depth,
            kept_cap: options.max_nodes.max(1),
            max_visited,
            deadline: Instant::now() + Duration::from_millis(AX_WALK_BUDGET_MS),
            matcher: matcher.as_ref(),
            skip_paths: &[],
            visited: 0,
            kept: *count,
            truncated: *truncated,
        };
        let mut nodes = walk_ax_node_smart(elem, path.clone(), depth, false, &mut ctx);
        *count = ctx.kept.max(1);
        *truncated = ctx.truncated;
        if nodes.len() == 1 {
            nodes.remove(0)
        } else {
            AxNode {
                path,
                role: "AXGroup".to_string(),
                enabled: true,
                bounds: Some(window_bounds),
                children: nodes,
                ..AxNode::default()
            }
        }
    }

    /// Walks a regular macOS window with `AXWebArea`-first prioritization when the window
    /// hosts web/Electron content, preserving every node's exact original AX path.
    pub fn walk_window_tree_with_web_areas(
        win_elem: AXUIElementRef,
        window: &WindowInfo,
        options: &ObserveOptions,
        web_areas: &[(String, CfOwned)],
        count: &mut usize,
        truncated: &mut bool,
    ) -> AxNode {
        let matcher = QueryMatcher::compile(options.query.as_deref());
        let max_visited = if matcher.is_some() {
            MAX_VISITED_WITH_QUERY
        } else {
            MAX_VISITED_NO_QUERY
        };
        // Unfiltered web observe caps kept nodes deterministically (when caller didn't pass a tiny cap)
        // so consecutive `observe` + `observe(since: "latest")` stay < 100ms and 100% deterministic!
        let effective_max_nodes =
            if matcher.is_none() && !web_areas.is_empty() && options.max_nodes > 160 {
                120
            } else {
                options.max_nodes.max(1)
            };
        // Protected page lookups must reach the video overlay *after* the feed.
        // Give the same bounded walk more time under load. The deadline is a
        // ceiling, never a delay. Browser tabs/toolbars cannot be page targets.
        let page_only = crate::engine::is_task_page_query(options.query.as_deref());
        let budget_ms = if page_only {
            1400
        } else if matcher.is_some() {
            AX_WALK_BUDGET_MS
        } else if !web_areas.is_empty() {
            90
        } else {
            AX_WALK_BUDGET_MS
        };
        let deadline = Instant::now() + Duration::from_millis(budget_ms);

        if web_areas.is_empty() {
            return walk_ax_node_with_options(
                win_elem,
                "0".to_string(),
                0,
                window.bounds,
                options,
                count,
                truncated,
            );
        }

        let mut root = AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            title: ax_attr_string(win_elem, "AXTitle").or_else(|| Some(window.title.clone())),
            enabled: true,
            bounds: ax_attr_rect(win_elem).or(Some(window.bounds)),
            ..AxNode::default()
        };

        let web_paths: Vec<String> = web_areas.iter().map(|(p, _)| p.clone()).collect();
        let web_kept_cap = if matcher.is_some() {
            effective_max_nodes
        } else {
            (effective_max_nodes * 4 / 5)
                .max(effective_max_nodes.saturating_sub(24))
                .max(1)
        };

        let mut ctx = AxWalkContext {
            window_bounds: window.bounds,
            max_depth: options.max_depth.max(WEB_AREA_MAX_DEPTH),
            kept_cap: web_kept_cap,
            max_visited,
            deadline,
            matcher: matcher.as_ref(),
            skip_paths: &[],
            visited: 1,
            kept: usize::from(matcher.is_none()),
            truncated: false,
        };

        for (wa_path, wa_elem) in web_areas {
            if ctx.kept >= ctx.kept_cap || ctx.visited >= ctx.max_visited {
                ctx.truncated = true;
                break;
            }
            let sub = walk_ax_node_smart(wa_elem.0, wa_path.clone(), 0, true, &mut ctx);
            root.children.extend(sub);
        }

        // Walk remaining browser/Electron chrome (skipping already-walked AXWebArea roots)
        // within the remaining max_nodes, visited, and wall-clock budgets.
        ctx.kept_cap = effective_max_nodes;
        ctx.max_depth = options.max_depth;
        ctx.skip_paths = &web_paths;
        if !page_only
            && ctx.kept < ctx.kept_cap
            && ctx.visited < ctx.max_visited
            && Instant::now() < ctx.deadline
        {
            let raw_children = ax_children(win_elem, "AXChildren");
            for (idx, child) in raw_children.into_iter().enumerate() {
                if ctx.kept >= ctx.kept_cap
                    || ctx.visited >= ctx.max_visited
                    || Instant::now() >= ctx.deadline
                {
                    ctx.truncated = true;
                    break;
                }
                let child_path = format!("0.{idx}");
                let sub = walk_ax_node_smart(child.0, child_path, 1, false, &mut ctx);
                root.children.extend(sub);
            }
        }

        *count = ctx.kept.max(1);
        *truncated = ctx.truncated;
        root
    }

    pub fn extract_scroll_info_macos(
        win_elem: AXUIElementRef,
        window_bounds: Rect,
        web_areas: &[(String, CfOwned)],
    ) -> Option<ScrollInfo> {
        let mut info = ScrollInfo::default();
        let inspect_scrollbar =
            |info: &mut ScrollInfo, bar: AXUIElementRef, force_vertical: Option<bool>| {
                if ax_attr_bool(bar, "AXEnabled") == Some(false) {
                    return;
                }
                let orientation = ax_attr_string(bar, "AXOrientation").unwrap_or_default();
                let bounds = ax_attr_rect(bar);
                let is_horizontal = match force_vertical {
                    Some(true) => false,
                    Some(false) => true,
                    None => {
                        orientation.eq_ignore_ascii_case("AXHorizontalOrientation")
                            || bounds.is_some_and(|b| b.width > b.height * 2.0 && b.height > 0.0)
                    }
                };
                let val = ax_attr_string(bar, "AXValue")
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let pct = (val * 100.0).round() as u8;
                if is_horizontal {
                    if !info.horizontal_scrollable {
                        info.horizontal_scrollable = true;
                        info.horizontal_pct = Some(pct);
                        info.can_scroll_left = val > 0.01;
                        info.can_scroll_right = val < 0.99;
                    }
                } else if !info.vertical_scrollable {
                    info.vertical_scrollable = true;
                    info.vertical_pct = Some(pct);
                    info.can_scroll_up = val > 0.01;
                    info.can_scroll_down = val < 0.99;
                }
            };

        // Shallow BFS up to depth 10 to find primary AXScrollArea elements (Chrome sits at depth ~8)
        let mut scroll_areas: Vec<(f64, CfOwned)> = Vec::new();
        let mut queue: std::collections::VecDeque<(CfOwned, usize)> =
            std::collections::VecDeque::new();
        if let Some(root_retained) = CfOwned::retain(win_elem) {
            queue.push_back((root_retained, 0));
        }
        let mut visited = 0usize;
        while let Some((elem, depth)) = queue.pop_front() {
            if visited >= 96 || scroll_areas.len() >= 6 {
                break;
            }
            visited += 1;
            let role = ax_attr_string(elem.0, "AXRole").unwrap_or_default();
            if role == "AXScrollArea" {
                let area = ax_attr_rect(elem.0)
                    .map(|r| r.width.max(0.0) * r.height.max(0.0))
                    .unwrap_or(0.0);
                scroll_areas.push((area, elem));
                continue;
            }
            if depth < 10
                && matches!(
                    role.as_str(),
                    "AXWindow"
                        | "AXGroup"
                        | "AXSplitGroup"
                        | "AXTabGroup"
                        | "AXSection"
                        | "AXGenericElement"
                        | "AXUnknown"
                )
            {
                for child in ax_children(elem.0, "AXChildren") {
                    queue.push_back((child, depth + 1));
                }
            }
        }

        scroll_areas.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        for (_, sa) in &scroll_areas {
            if let Some(vbar) = ax_copy_attr(sa.0, "AXVerticalScrollBar") {
                inspect_scrollbar(&mut info, vbar.0, Some(true));
            }
            if let Some(hbar) = ax_copy_attr(sa.0, "AXHorizontalScrollBar") {
                inspect_scrollbar(&mut info, hbar.0, Some(false));
            }
            if info.vertical_scrollable && info.horizontal_scrollable {
                break;
            }
        }

        // Fallback for Chromium/Electron/macOS overlay scrollbars where AXVerticalScrollBar is hidden:
        // compare AXWebArea content bounds (and top-level descendant bounds) against visible window bounds!
        if !info.vertical_scrollable {
            for (_, wa) in web_areas {
                let mut content_min_y = window_bounds.y;
                let mut content_max_y = window_bounds.y + window_bounds.height;
                if let Some(wb) = ax_attr_rect(wa.0) {
                    content_min_y = content_min_y.min(wb.y);
                    content_max_y = content_max_y.max(wb.y + wb.height);
                }
                let mut stack: Vec<(CfOwned, usize)> = Vec::new();
                if let Some(wa_ret) = CfOwned::retain(wa.0) {
                    stack.push((wa_ret, 0));
                }
                let mut probed = 0usize;
                while let Some((el, d)) = stack.pop() {
                    if probed >= 24 {
                        break;
                    }
                    probed += 1;
                    if let Some(b) = ax_attr_rect(el.0)
                        && b.width > 2.0
                        && b.height > 2.0
                    {
                        content_min_y = content_min_y.min(b.y);
                        content_max_y = content_max_y.max(b.y + b.height);
                    }
                    if d < 5 {
                        for c in ax_children(el.0, "AXChildren").into_iter().take(16) {
                            stack.push((c, d + 1));
                        }
                    }
                }
                let content_h = content_max_y - content_min_y;
                if window_bounds.height > 40.0 && content_h > window_bounds.height + 24.0 {
                    let max_scroll = (content_h - window_bounds.height).max(1.0);
                    let scrolled = (window_bounds.y - content_min_y).clamp(0.0, max_scroll);
                    let ratio = (scrolled / max_scroll).clamp(0.0, 1.0);
                    info.vertical_scrollable = true;
                    info.vertical_pct = Some((ratio * 100.0).round() as u8);
                    info.can_scroll_up = ratio > 0.01;
                    info.can_scroll_down = ratio < 0.99;
                    break;
                }
            }
        }
        if !info.horizontal_scrollable {
            for (_, wa) in web_areas {
                if let Some(wb) = ax_attr_rect(wa.0)
                    && window_bounds.width > 40.0
                    && wb.width > window_bounds.width + 24.0
                {
                    let max_scroll = (wb.width - window_bounds.width).max(1.0);
                    let scrolled = (window_bounds.x - wb.x).clamp(0.0, max_scroll);
                    let ratio = (scrolled / max_scroll).clamp(0.0, 1.0);
                    info.horizontal_scrollable = true;
                    info.horizontal_pct = Some((ratio * 100.0).round() as u8);
                    info.can_scroll_left = ratio > 0.01;
                    info.can_scroll_right = ratio < 0.99;
                    break;
                }
            }
        }

        if info.is_scrollable() {
            Some(info)
        } else {
            None
        }
    }

    /// Inspects attached sheets, modal dialogs, popovers, and open context menus on an app/window.
    pub fn collect_modal_and_popup_nodes(
        app_elem: AXUIElementRef,
        win_elem: Option<AXUIElementRef>,
        window_bounds: Rect,
        options: &ObserveOptions,
        count: &mut usize,
        truncated: &mut bool,
    ) -> Vec<AxNode> {
        let mut modals = Vec::new();
        // Compare retained AX objects, never titles, labels or coincident bounds.
        let is_root = |elem| win_elem.is_some_and(|root| unsafe { CFEqual(root, elem) != 0 });
        let modal_opts = ObserveOptions {
            max_nodes: options.max_nodes.clamp(40, 160),
            max_depth: 8,
            include_menus: false,
            query: options.query.clone(),
        };

        // 1. Attached sheets on the target window (`AXSheets`)
        if let Some(we) = win_elem {
            for (idx, sheet) in ax_children(we, "AXSheets").into_iter().enumerate() {
                let node = walk_ax_node_with_options(
                    sheet.0,
                    format!("sheet.{idx}"),
                    1,
                    window_bounds,
                    &modal_opts,
                    count,
                    truncated,
                );
                modals.push(node);
            }
            // Check direct window children for AXSheet / AXPopover / open AXMenu
            for (idx, child) in ax_children(we, "AXChildren").into_iter().enumerate() {
                let role = ax_attr_string(child.0, "AXRole").unwrap_or_default();
                if matches!(role.as_str(), "AXSheet" | "AXPopover" | "AXMenu") {
                    let node = walk_ax_node_with_options(
                        child.0,
                        format!("0.{idx}"),
                        1,
                        window_bounds,
                        &modal_opts,
                        count,
                        truncated,
                    );
                    modals.push(node);
                }
            }
        }

        // 2. App-level open context menus, popovers, or modal dialogs (`AXChildren` & `AXWindows`)
        for (idx, child) in ax_children(app_elem, "AXChildren").into_iter().enumerate() {
            let role = ax_attr_string(child.0, "AXRole").unwrap_or_default();
            if matches!(
                role.as_str(),
                "AXMenu" | "AXPopover" | "AXSheet" | "AXDialog"
            ) {
                let node = super::modal_entry(is_root(child.0), format!("appmenu.{idx}"), |path| {
                    walk_ax_node_with_options(
                        child.0,
                        path,
                        1,
                        window_bounds,
                        &modal_opts,
                        count,
                        truncated,
                    )
                });
                modals.push(node);
            }
        }

        for (idx, w) in ax_children(app_elem, "AXWindows").into_iter().enumerate() {
            let is_modal = ax_attr_bool(w.0, "AXModal").unwrap_or(false);
            let subrole = ax_attr_string(w.0, "AXSubrole").unwrap_or_default();
            let role = ax_attr_string(w.0, "AXRole").unwrap_or_default();
            if is_modal
                || matches!(role.as_str(), "AXSheet" | "AXDialog" | "AXPopover")
                || matches!(subrole.as_str(), "AXDialog" | "AXSystemDialog")
            {
                let mut node = super::modal_entry(is_root(w.0), format!("popup.{idx}"), |path| {
                    walk_ax_node_with_options(
                        w.0,
                        path,
                        1,
                        window_bounds,
                        &modal_opts,
                        count,
                        truncated,
                    )
                });
                if node.role == "AXWindow" {
                    node.role = "AXDialog".to_string();
                }
                modals.push(node);
            }
        }

        modals
    }

    pub fn resolve_element_by_path(
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<CfOwned, PlatformError> {
        if let Some(rest_after_at) = node_path.strip_prefix("extras@") {
            let (pid_str, path_rest) = match rest_after_at.find('.') {
                Some(dot) => (&rest_after_at[..dot], &rest_after_at[dot..]),
                None => (rest_after_at, ""),
            };
            let extra_pid: i32 = pid_str.parse().map_err(|_| {
                PlatformError::ElementNotFound(format!("invalid extras pid in path: {node_path}"))
            })?;
            let extra_app = unsafe { CfOwned::new(AXUIElementCreateApplication(extra_pid)) }
                .ok_or_else(|| PlatformError::AppNotFound(format!("pid {extra_pid}")))?;
            let extras_bar = ax_copy_attr(extra_app.0, "AXExtrasMenuBar").ok_or_else(|| {
                PlatformError::ElementNotFound("AXExtrasMenuBar unavailable".to_string())
            })?;
            return walk_indices(extras_bar, path_rest);
        }

        let app_elem = create_ax_application(window.pid)
            .ok_or_else(|| PlatformError::AppNotFound(format!("pid {}", window.pid)))?;

        if let Some(dock_rest) = node_path.strip_prefix("dock") {
            return walk_indices(app_elem, dock_rest);
        }
        if let Some(desktop_rest) = node_path.strip_prefix("desktop") {
            return walk_indices(app_elem, desktop_rest);
        }
        if let Some(cc_rest) = node_path.strip_prefix("appwin") {
            let wins = ax_children(app_elem.0, "AXWindows");
            let mut segs = cc_rest.split('.').filter(|s| !s.is_empty());
            let idx: usize = segs
                .next()
                .ok_or_else(|| PlatformError::ElementNotFound("missing appwin index".to_string()))?
                .parse()
                .map_err(|_| PlatformError::ElementNotFound("invalid appwin index".to_string()))?;
            let win = wins.into_iter().nth(idx).ok_or_else(|| {
                PlatformError::ElementNotFound(format!("appwin {idx} out of bounds"))
            })?;
            let tail: String = segs.map(|s| format!(".{s}")).collect();
            return walk_indices(win, &tail);
        }
        if let Some(appmenu_rest) = node_path.strip_prefix("appmenu") {
            return walk_indices(app_elem, appmenu_rest);
        }
        if let Some(popup_rest) = node_path.strip_prefix("popup") {
            let wins = ax_children(app_elem.0, "AXWindows");
            let mut segs = popup_rest.split('.').filter(|s| !s.is_empty());
            let idx: usize = segs
                .next()
                .ok_or_else(|| PlatformError::ElementNotFound("missing popup index".to_string()))?
                .parse()
                .map_err(|_| PlatformError::ElementNotFound("invalid popup index".to_string()))?;
            let win = wins.into_iter().nth(idx).ok_or_else(|| {
                PlatformError::ElementNotFound(format!("popup {idx} out of bounds"))
            })?;
            let tail: String = segs.map(|s| format!(".{s}")).collect();
            return walk_indices(win, &tail);
        }
        if let Some(menu_rest) = node_path.strip_prefix("menu") {
            let menu_bar = ax_copy_attr(app_elem.0, "AXMenuBar").ok_or_else(|| {
                PlatformError::ElementNotFound("AXMenuBar unavailable".to_string())
            })?;
            return walk_indices(menu_bar, menu_rest);
        }
        if let Some(extras_rest) = node_path.strip_prefix("extras") {
            let extras_bar = ax_copy_attr(app_elem.0, "AXExtrasMenuBar").ok_or_else(|| {
                PlatformError::ElementNotFound("AXExtrasMenuBar unavailable".to_string())
            })?;
            return walk_indices(extras_bar, extras_rest);
        }

        let win_elem = find_ax_window_element(app_elem.0, window)
            .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;

        if let Some(sheet_rest) = node_path.strip_prefix("sheet") {
            let sheets = ax_children(win_elem.0, "AXSheets");
            let mut segs = sheet_rest.split('.').filter(|s| !s.is_empty());
            let idx: usize = segs
                .next()
                .ok_or_else(|| PlatformError::ElementNotFound("missing sheet index".to_string()))?
                .parse()
                .map_err(|_| PlatformError::ElementNotFound("invalid sheet index".to_string()))?;
            let sheet = sheets.into_iter().nth(idx).ok_or_else(|| {
                PlatformError::ElementNotFound(format!("sheet {idx} out of bounds"))
            })?;
            let tail: String = segs.map(|s| format!(".{s}")).collect();
            return walk_indices(sheet, &tail);
        }

        let rest = node_path.strip_prefix("0").unwrap_or(node_path);
        walk_indices(win_elem, rest)
    }

    fn walk_indices(start: CfOwned, rest: &str) -> Result<CfOwned, PlatformError> {
        let mut current = start;
        for seg in rest.split('.').filter(|s| !s.is_empty()) {
            let idx: usize = seg.parse().map_err(|_| {
                PlatformError::ElementNotFound(format!("invalid path segment: {seg}"))
            })?;
            let children = ax_children(current.0, "AXChildren");
            current = children.into_iter().nth(idx).ok_or_else(|| {
                PlatformError::ElementNotFound(format!("child index {idx} out of bounds"))
            })?;
        }
        Ok(current)
    }

    pub fn keycode_for_name(name: &str) -> Option<u16> {
        let code = match name.to_ascii_lowercase().as_str() {
            "a" => 0,
            "s" => 1,
            "d" => 2,
            "f" => 3,
            "h" => 4,
            "g" => 5,
            "z" => 6,
            "x" => 7,
            "c" => 8,
            "v" => 9,
            "b" => 11,
            "q" => 12,
            "w" => 13,
            "e" => 14,
            "r" => 15,
            "y" => 16,
            "t" => 17,
            "1" => 18,
            "2" => 19,
            "3" => 20,
            "4" => 21,
            "6" => 22,
            "5" => 23,
            "=" => 24,
            "9" => 25,
            "7" => 26,
            "-" => 27,
            "8" => 28,
            "0" => 29,
            "]" => 30,
            "o" => 31,
            "u" => 32,
            "[" => 33,
            "i" => 34,
            "p" => 35,
            "return" | "enter" => 36,
            "l" => 37,
            "j" => 38,
            "'" => 39,
            "k" => 40,
            ";" => 41,
            "\\" => 42,
            "," => 43,
            "/" => 44,
            "n" => 45,
            "m" => 46,
            "." => 47,
            "tab" => 48,
            "space" => 49,
            "`" => 50,
            "backspace" | "delete" => 51,
            "esc" | "escape" => 53,
            "f1" => 122,
            "f2" => 120,
            "f3" => 99,
            "f4" => 118,
            "f5" => 96,
            "f6" => 97,
            "f7" => 98,
            "f8" => 100,
            "f9" => 101,
            "f10" => 109,
            "f11" => 103,
            "f12" => 111,
            "left" => 123,
            "right" => 124,
            "down" => 125,
            "up" => 126,
            "home" => 115,
            "end" => 119,
            "pageup" => 116,
            "pagedown" => 121,
            "forwarddelete" => 117,
            _ => return None,
        };
        Some(code)
    }

    pub unsafe extern "C" fn observer_callback(
        _observer: AXObserverRef,
        _element: AXUIElementRef,
        _notification: CFStringRef,
        refcon: *mut c_void,
    ) {
        if refcon.is_null() {
            return;
        }
        // SAFETY: refcon points to a live Arc<Notify> kept alive for the observer thread's lifetime.
        let notify = unsafe { &*(refcon as *const Notify) };
        notify.notify_waiters();
    }
}

#[cfg(target_os = "macos")]
type InstalledAppsCacheEntry = (Instant, Vec<(String, String)>);

#[cfg(target_os = "macos")]
static INSTALLED_APPS_FAST_CACHE: OnceLock<std::sync::Mutex<Option<InstalledAppsCacheEntry>>> =
    OnceLock::new();

#[cfg(target_os = "macos")]
static INSTALLED_APPS_MDFIND_CACHE: OnceLock<std::sync::Mutex<Option<InstalledAppsCacheEntry>>> =
    OnceLock::new();

#[cfg(target_os = "macos")]
type DockItemsCacheEntry = (Instant, WindowInfo, Vec<DockItemInfo>);

#[cfg(target_os = "macos")]
static DOCK_ITEMS_MICRO_CACHE: OnceLock<std::sync::Mutex<Option<DockItemsCacheEntry>>> =
    OnceLock::new();

#[cfg(target_os = "macos")]
fn scan_app_bundles_dir(dir: &std::path::Path, depth: usize, out: &mut Vec<(String, String)>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.starts_with('.') {
            continue;
        }
        if let Some(stem) = fname.strip_suffix(".app") {
            out.push((stem.to_string(), path.to_string_lossy().to_string()));
        } else if depth > 1
            && !matches!(
                fname,
                "node_modules"
                    | "Contents"
                    | "Resources"
                    | "Frameworks"
                    | "PlugIns"
                    | "__pycache__"
            )
            && entry.file_type().is_ok_and(|ft| ft.is_dir())
        {
            scan_app_bundles_dir(&path, depth - 1, out);
        }
    }
}

#[cfg(target_os = "macos")]
fn dedup_installed_apps(mut found: Vec<(String, String)>) -> Vec<(String, String)> {
    let home_apps = std::env::var("HOME")
        .ok()
        .map(|h| format!("{h}/Applications/"));
    let path_rank = |p: &str| -> u8 {
        if p.starts_with("/Applications/") {
            3
        } else if p.starts_with("/System/Applications/") {
            2
        } else if home_apps.as_deref().is_some_and(|ha| p.starts_with(ha)) {
            1
        } else {
            0
        }
    };
    found.sort_by(|a, b| path_rank(&b.1).cmp(&path_rank(&a.1)).then(a.0.cmp(&b.0)));
    let mut seen = std::collections::HashSet::new();
    found.retain(|(name, _)| seen.insert(name.to_ascii_lowercase()));
    found
}

/// Fast (~5-15ms) directory scan of `/Applications`, `/System/Applications`,
/// `/System/Applications/Utilities`, and `~/Applications` up to depth 4 (catches nested
/// bundles such as `~/Applications/Unity/6000.3.29f1/Unity.app` without blocking on `mdfind`).
#[cfg(target_os = "macos")]
async fn scan_installed_apps_fast_cached() -> Vec<(String, String)> {
    let cache = INSTALLED_APPS_FAST_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((ts, ref cached)) = *guard
        && ts.elapsed() < Duration::from_secs(30)
    {
        return cached.clone();
    }

    let raw_found: Vec<(String, String)> = tokio::task::spawn_blocking(|| {
        let mut list = Vec::new();
        let mut roots = vec![
            (std::path::PathBuf::from("/Applications"), 3usize),
            (std::path::PathBuf::from("/System/Applications"), 3usize),
            (
                std::path::PathBuf::from("/System/Applications/Utilities"),
                2usize,
            ),
        ];
        if let Ok(home) = std::env::var("HOME") {
            roots.push((std::path::PathBuf::from(home).join("Applications"), 4usize));
        }
        for (root, depth) in roots {
            scan_app_bundles_dir(&root, depth, &mut list);
        }
        list
    })
    .await
    .unwrap_or_default();

    let found = dedup_installed_apps(raw_found);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), found.clone()));
    }
    found
}

/// Full Spotlight (`mdfind`) scan for apps installed outside standard Applications roots.
#[cfg(target_os = "macos")]
async fn scan_installed_apps_mdfind_cached() -> Vec<(String, String)> {
    let cache = INSTALLED_APPS_MDFIND_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((ts, ref cached)) = *guard
        && ts.elapsed() < Duration::from_secs(60)
    {
        return cached.clone();
    }

    let mut found = Vec::new();
    let mdfind_fut = tokio::process::Command::new("/usr/bin/mdfind")
        .arg("kMDItemContentTypeTree == 'com.apple.application-bundle'")
        .output();
    if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_millis(1500), mdfind_fut).await
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            let p = line.trim();
            if p.is_empty() || !p.ends_with(".app") {
                continue;
            }
            // Skip nested helper .app bundles inside other .app bundles
            if p.matches(".app/").count() > 0 {
                continue;
            }
            if let Some(fname) = std::path::Path::new(p).file_name().and_then(|s| s.to_str())
                && let Some(stem) = fname.strip_suffix(".app")
            {
                found.push((stem.to_string(), p.to_string()));
            }
        }
    }

    let found = dedup_installed_apps(found);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), found.clone()));
    }
    found
}

#[cfg(target_os = "macos")]
fn score_discovered_candidate(a: &DiscoveredAppInfo, cleaned_query: &str, raw_query: &str) -> u32 {
    let mut base = score_app_name(&a.name, cleaned_query);
    if cleaned_query != raw_query {
        base = base.max(score_app_name(&a.name, raw_query));
    }
    if base > 0 {
        return base;
    }
    let ql = cleaned_query.to_ascii_lowercase();
    let aliases = app_aliases_for(cleaned_query);
    let matches_meta = |text: &str| {
        let tl = text.to_ascii_lowercase();
        (!ql.is_empty() && tl.contains(&ql))
            || aliases
                .iter()
                .any(|al| tl.contains(&al.to_ascii_lowercase()))
    };
    if a.bundle_id.as_deref().is_some_and(matches_meta)
        || a.path.as_deref().is_some_and(matches_meta)
    {
        return 250;
    }
    0
}

#[async_trait]
impl PlatformDriver for MacOsPlatformDriver {
    async fn permissions(&self) -> PermissionStatus {
        #[cfg(target_os = "macos")]
        {
            let accessibility_trusted = Self::accessibility_trusted();
            let screen_recording_granted = macos_screen::screen_recording_granted();
            PermissionStatus {
                accessibility_trusted,
                screen_recording_granted,
                platform: "macos".to_string(),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            PermissionStatus {
                accessibility_trusted: false,
                screen_recording_granted: false,
                platform: std::env::consts::OS.to_string(),
            }
        }
    }

    async fn list_apps(&self, query: Option<&str>) -> Result<Vec<AppInfo>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let q = query.map(|s| s.trim().to_ascii_lowercase());
            let apps = tokio::task::spawn_blocking(move || {
                let active_pid = sys::focused_app_pid();
                let windows = sys::list_windows_sync();
                let mut seen: HashMap<i32, AppInfo> = HashMap::new();
                for w in windows {
                    seen.entry(w.pid).or_insert_with(|| AppInfo {
                        pid: w.pid,
                        name: w.app_name,
                        bundle_id: None,
                        is_active: active_pid == Some(w.pid),
                    });
                }
                let mut list: Vec<AppInfo> = seen.into_values().collect();
                if let Some(filter) = q
                    && !filter.is_empty()
                {
                    list.retain(|a| {
                        app_name_matches(&a.name, &filter)
                            || a.bundle_id
                                .as_deref()
                                .is_some_and(|b| b.to_ascii_lowercase().contains(&filter))
                    });
                }
                list.sort_by(|a, b| b.is_active.cmp(&a.is_active).then(a.name.cmp(&b.name)));
                list
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?;
            Ok(apps)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = query;
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn list_dock_items(&self) -> Result<(WindowInfo, Vec<DockItemInfo>), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let cache = DOCK_ITEMS_MICRO_CACHE.get_or_init(|| std::sync::Mutex::new(None));
            if let Ok(guard) = cache.lock()
                && let Some((ts, ref win, ref items)) = *guard
                && ts.elapsed() < Duration::from_millis(300)
            {
                return Ok((win.clone(), items.clone()));
            }
            let tree = self
                .observe_tree(
                    &TargetSelector {
                        app: Some("Dock".to_string()),
                        ..TargetSelector::default()
                    },
                    ObserveOptions::default(),
                )
                .await?;
            let mut items = Vec::new();
            crate::platform::collect_dock_items_from_ax(&tree.root, &mut items);
            if let Ok(mut guard) = cache.lock() {
                *guard = Some((Instant::now(), tree.window.clone(), items.clone()));
            }
            Ok((tree.window, items))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn discover_apps(
        &self,
        query: Option<&str>,
        include_installed: bool,
    ) -> Result<Vec<DiscoveredAppInfo>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let q_trimmed = query
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let expand_all = include_installed || q_trimmed.is_some();

            let running = self.list_apps(None).await?;
            let dock_items: Vec<DockItemInfo> = self
                .list_dock_items()
                .await
                .map(|(_, items)| items)
                .unwrap_or_default();

            let mut by_key: HashMap<String, DiscoveredAppInfo> = HashMap::new();

            // 1. Running GUI apps
            for app in running {
                let key = app.name.to_ascii_lowercase();
                by_key.insert(
                    key,
                    DiscoveredAppInfo {
                        name: app.name,
                        running: true,
                        pid: Some(app.pid),
                        bundle_id: app.bundle_id,
                        path: None,
                        on_dock: false,
                        dock_bounds: None,
                        is_active: Some(app.is_active),
                    },
                );
            }

            // 2. Enrich running apps with Dock bounds & merge Dock items when expanding
            for item in &dock_items {
                if item.subrole.as_deref() == Some("AXSeparatorDockItem")
                    || item.subrole.as_deref() == Some("AXSpacerDockItem")
                {
                    continue;
                }
                let key = item.name.to_ascii_lowercase();
                if let Some(existing) = by_key.get_mut(&key) {
                    existing.on_dock = true;
                    existing.dock_bounds = item.bounds;
                } else if expand_all {
                    by_key.insert(
                        key,
                        DiscoveredAppInfo {
                            name: item.name.clone(),
                            running: false,
                            pid: None,
                            bundle_id: None,
                            path: None,
                            on_dock: true,
                            dock_bounds: item.bounds,
                            is_active: None,
                        },
                    );
                }
            }

            // 3. Scan installed .app bundles (fast dir scan first; only block on mdfind if needed)
            let cleaned_opt = q_trimmed.as_deref().map(clean_target_with_hint);
            if expand_all {
                let merge_installed =
                    |by_key: &mut HashMap<String, DiscoveredAppInfo>,
                     installed: Vec<(String, String)>| {
                        for (name, bundle_path) in installed {
                            let key = name.to_ascii_lowercase();
                            if let Some(existing) = by_key.get_mut(&key) {
                                if existing.path.is_none() {
                                    existing.path = Some(bundle_path);
                                }
                            } else {
                                by_key.insert(
                                    key,
                                    DiscoveredAppInfo {
                                        name,
                                        running: false,
                                        pid: None,
                                        bundle_id: None,
                                        path: Some(bundle_path),
                                        on_dock: false,
                                        dock_bounds: None,
                                        is_active: None,
                                    },
                                );
                            }
                        }
                    };

                let fast_installed = scan_installed_apps_fast_cached().await;
                merge_installed(&mut by_key, fast_installed);

                let already_high_confidence = if let (Some(raw_q), Some(cleaned)) =
                    (q_trimmed.as_deref(), cleaned_opt.as_ref())
                {
                    let cq = if cleaned.target.is_empty() {
                        raw_q
                    } else {
                        cleaned.target.as_str()
                    };
                    by_key
                        .values()
                        .map(|a| score_discovered_candidate(a, cq, raw_q))
                        .max()
                        .unwrap_or(0)
                        >= 800
                } else {
                    false
                };

                if !already_high_confidence {
                    let mdfind_installed = scan_installed_apps_mdfind_cached().await;
                    merge_installed(&mut by_key, mdfind_installed);
                } else if INSTALLED_APPS_MDFIND_CACHE
                    .get()
                    .and_then(|m| m.lock().ok())
                    .is_none_or(|g| g.is_none())
                {
                    // Warm mdfind cache in background so future non-standard path queries stay fast.
                    tokio::spawn(async {
                        let _ = scan_installed_apps_mdfind_cached().await;
                    });
                }
            }

            let mut results: Vec<DiscoveredAppInfo> = by_key.into_values().collect();
            if let (Some(raw_q), Some(cleaned)) = (q_trimmed.as_deref(), cleaned_opt.as_ref()) {
                let cq = if cleaned.target.is_empty() {
                    raw_q
                } else {
                    cleaned.target.as_str()
                };
                let hint = cleaned.hint;
                let mut scored: Vec<(u32, u32, DiscoveredAppInfo)> = results
                    .into_iter()
                    .filter_map(|a| {
                        let base = score_discovered_candidate(&a, cq, raw_q);
                        if base == 0 {
                            return None;
                        }
                        let total = base
                            + dock_spatial_bonus(a.on_dock, hint)
                            + if a.running { 10 } else { 0 };
                        Some((total, base, a))
                    })
                    .collect();
                scored.sort_by(|a, b| {
                    b.0.cmp(&a.0)
                        .then(b.1.cmp(&a.1))
                        .then(b.2.on_dock.cmp(&a.2.on_dock))
                        .then(b.2.running.cmp(&a.2.running))
                        .then(a.2.name.cmp(&b.2.name))
                });
                results = scored.into_iter().map(|(_, _, a)| a).collect();
            } else {
                results.sort_by(|a, b| {
                    b.is_active
                        .unwrap_or(false)
                        .cmp(&a.is_active.unwrap_or(false))
                        .then(b.running.cmp(&a.running))
                        .then(b.on_dock.cmp(&a.on_dock))
                        .then(a.name.cmp(&b.name))
                });
            }
            Ok(results)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (query, include_installed);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn launch_app_by_open(&self, app_or_path: &str) -> Result<String, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let trimmed = app_or_path.trim();
            if trimmed.is_empty() {
                return Err(PlatformError::ActionFailed(
                    "app name or path must be non-empty".to_string(),
                ));
            }
            let expanded = if let Some(rest) = trimmed.strip_prefix("~/")
                && let Ok(home) = std::env::var("HOME")
            {
                format!("{home}/{rest}")
            } else {
                trimmed.to_string()
            };
            let is_path = (expanded.starts_with('/') || expanded.ends_with(".app"))
                && std::path::Path::new(&expanded).exists();

            let open_arg = if is_path {
                expanded
            } else {
                canonical_open_name(&expanded)
            };

            let mut cmd = tokio::process::Command::new("/usr/bin/open");
            if is_path {
                cmd.arg(&open_arg);
            } else {
                cmd.arg("-a").arg(&open_arg);
            }
            let output = cmd
                .output()
                .await
                .map_err(|e| PlatformError::ActionFailed(format!("failed to run open: {e}")))?;
            if output.status.success() {
                Ok(if is_path {
                    format!("opened {open_arg}")
                } else {
                    format!("opened -a {open_arg}")
                })
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                Err(PlatformError::ActionFailed(format!(
                    "open failed for `{open_arg}`: {stderr}"
                )))
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = app_or_path;
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn launch_app_with_url(
        &self,
        app_or_path: &str,
        url: &str,
    ) -> Result<String, PlatformError> {
        let valid_url = validate_launch_url(url)?;
        #[cfg(target_os = "macos")]
        {
            let trimmed = app_or_path.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') {
                return Err(PlatformError::ActionFailed(
                    "app name or path must be non-empty and cannot start with `-`".to_string(),
                ));
            }
            let expanded = if let Some(rest) = trimmed.strip_prefix("~/")
                && let Ok(home) = std::env::var("HOME")
            {
                format!("{home}/{rest}")
            } else {
                trimmed.to_string()
            };
            let is_path = (expanded.starts_with('/') || expanded.ends_with(".app"))
                && std::path::Path::new(&expanded).exists();

            let open_arg = if is_path {
                expanded
            } else {
                canonical_open_name(&expanded)
            };

            let output = tokio::process::Command::new("/usr/bin/open")
                .arg("-a")
                .arg(&open_arg)
                .arg(&valid_url)
                .output()
                .await
                .map_err(|e| PlatformError::ActionFailed(format!("failed to run open: {e}")))?;
            if output.status.success() {
                Ok(format!("opened -a {open_arg} {valid_url}"))
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                Err(PlatformError::ActionFailed(format!(
                    "open failed for `{open_arg}` with URL `{valid_url}`: {stderr}"
                )))
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (app_or_path, valid_url);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn launch_app_background(
        &self,
        app_or_path: &str,
        bundle_id: Option<&str>,
        url: Option<&str>,
        new_window: bool,
    ) -> Result<BackgroundLaunchOutcome, PlatformError> {
        let valid_url = match url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(u) => Some(validate_launch_url(u)?),
            None => None,
        };
        #[cfg(target_os = "macos")]
        {
            let trimmed = app_or_path.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') {
                return Err(PlatformError::ActionFailed(
                    "app name or path must be non-empty and cannot start with `-`".to_string(),
                ));
            }
            let expanded = if let Some(rest) = trimmed.strip_prefix("~/")
                && let Ok(home) = std::env::var("HOME")
            {
                format!("{home}/{rest}")
            } else {
                trimmed.to_string()
            };
            let is_path = (expanded.starts_with('/') || expanded.ends_with(".app"))
                && std::path::Path::new(&expanded).exists();
            let resolved_target = if is_path {
                expanded
            } else if let Some(bid) = bundle_id.map(str::trim).filter(|s| !s.is_empty()) {
                bid.to_string()
            } else {
                canonical_open_name(&expanded)
            };

            let is_chromium = is_chromium_family_app(trimmed, bundle_id)
                || is_chromium_family_app(&resolved_target, bundle_id);
            let mut cli_args: Vec<String> = Vec::new();
            let mut new_instance = false;
            if new_window && is_chromium {
                cli_args.push("--new-window".to_string());
                if let Some(ref u) = valid_url {
                    cli_args.push(u.clone());
                }
                // Chromium singletons only process CLI arguments when invoked as a new instance
                // which forwards `--new-window <url>` to the running browser and exits cleanly.
                new_instance = true;
            }
            let args_json = if cli_args.is_empty() {
                None
            } else {
                serde_json::to_string(&cli_args).ok()
            };

            let target_for_msg = resolved_target.clone();
            let url_for_msg = valid_url.clone();
            tokio::task::spawn_blocking(move || {
                use std::ffi::{CStr, CString};

                let c_target = CString::new(resolved_target).map_err(|_| {
                    PlatformError::ActionFailed("invalid NUL in app target".to_string())
                })?;
                let c_url = match valid_url {
                    Some(u) => Some(CString::new(u).map_err(|_| {
                        PlatformError::ActionFailed("invalid NUL in URL".to_string())
                    })?),
                    None => None,
                };
                let c_args = match args_json {
                    Some(a) => Some(CString::new(a).map_err(|_| {
                        PlatformError::ActionFailed("invalid NUL in args".to_string())
                    })?),
                    None => None,
                };

                let mut out_pid: i32 = 0;
                let mut out_focus_preserved: bool = true;
                let mut out_err: *mut std::ffi::c_char = std::ptr::null_mut();

                let ok = unsafe {
                    sys::skyglide_launch_background(
                        c_target.as_ptr(),
                        c_url.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                        c_args.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                        new_instance,
                        &mut out_pid,
                        &mut out_focus_preserved,
                        &mut out_err,
                    )
                };

                if !ok {
                    let msg = if !out_err.is_null() {
                        let s = unsafe { CStr::from_ptr(out_err) }
                            .to_string_lossy()
                            .into_owned();
                        unsafe { sys::skyglide_bg_free_str(out_err) };
                        s
                    } else {
                        format!("background launch failed for `{target_for_msg}`")
                    };
                    return Err(PlatformError::ActionFailed(msg));
                }
                if !out_err.is_null() {
                    unsafe { sys::skyglide_bg_free_str(out_err) };
                }

                let detail = match (&url_for_msg, new_window) {
                    (Some(u), true) => {
                        format!("background launched `{target_for_msg}` in new window ({u})")
                    }
                    (Some(u), false) => {
                        format!("background launched `{target_for_msg}` with URL ({u})")
                    }
                    (None, true) => {
                        format!("background launched `{target_for_msg}` (new window)")
                    }
                    (None, false) => format!("background launched `{target_for_msg}`"),
                };
                Ok(BackgroundLaunchOutcome {
                    detail,
                    pid: (out_pid > 0).then_some(out_pid),
                    focus_preserved: out_focus_preserved,
                })
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (app_or_path, bundle_id, valid_url, new_window);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn frontmost_pid(&self) -> Option<i32> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(|| {
                let pid = unsafe { sys::skyglide_frontmost_pid() };
                (pid > 0).then_some(pid)
            })
            .await
            .ok()
            .flatten()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    async fn focus_identity(&self) -> Option<(i32, Option<u32>)> {
        #[cfg(target_os = "macos")]
        {
            let start = Instant::now();
            // The blocking task has no input path. A late result cannot authorize a dispatch.
            let (pid, id) = tokio::time::timeout(
                FOCUS_BUDGET,
                tokio::task::spawn_blocking(move || sys::checked_focus(start)),
            )
            .await
            .ok()?
            .ok()?
            .ok()?;
            return (start.elapsed() < FOCUS_BUDGET).then_some((pid, Some(id)));
        }
        #[cfg(not(target_os = "macos"))]
        None
    }
    async fn restore_frontmost_pid(&self, pid: i32) -> bool {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(move || unsafe { sys::skyglide_restore_frontmost_pid(pid) })
                .await
                .unwrap_or(false)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = pid;
            true
        }
    }

    async fn list_windows(
        &self,
        selector: &TargetSelector,
    ) -> Result<Vec<WindowInfo>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let sel = selector.clone();
            let list = tokio::task::spawn_blocking(move || {
                if let Some(surface) = VirtualSurface::from_selector(&sel) {
                    return sys::resolve_virtual_surface_window(surface)
                        .map(|(_, win)| vec![win])
                        .unwrap_or_default();
                }
                let matched: Vec<WindowInfo> = sys::list_windows_sync()
                    .into_iter()
                    .filter(|w| {
                        if let Some(pid) = sel.pid
                            && w.pid != pid
                        {
                            return false;
                        }
                        if let Some(wid) = sel.window_id
                            && w.window_id != wid
                        {
                            return false;
                        }
                        if let Some(bid) = sel.bundle_id.as_deref()
                            && sys::bundle_for_pid(w.pid).as_deref() != Some(bid)
                        {
                            return false;
                        }
                        if let Some(app_q) = sel.app.as_deref() {
                            let q = app_q.trim().to_ascii_lowercase();
                            if !q.is_empty()
                                && score_app_name(&w.app_name, app_q) == 0
                                && !w.app_name.to_ascii_lowercase().contains(&q)
                            {
                                return false;
                            }
                        }
                        if let Some(win_q) = sel.window.as_deref() {
                            let q = win_q.trim().to_ascii_lowercase();
                            if !q.is_empty() && !w.title.to_ascii_lowercase().contains(&q) {
                                return false;
                            }
                        }
                        true
                    })
                    .collect();
                if (sel.app.is_some() || sel.pid.is_some()) && unsafe { sys::AXIsProcessTrusted() }
                {
                    let mut unlocked = std::collections::HashSet::new();
                    for w in &matched {
                        if unlocked.insert(w.pid) {
                            let _ = sys::create_ax_application(w.pid);
                        }
                    }
                }
                matched
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?;
            Ok(list)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = selector;
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn observe_tree(
        &self,
        selector: &TargetSelector,
        options: ObserveOptions,
    ) -> Result<RawAxTree, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let sel = selector.clone();
            tokio::task::spawn_blocking(move || {
                if !unsafe { sys::AXIsProcessTrusted() } {
                    return Err(PlatformError::AccessibilityDenied);
                }
                let (app, mut window, other_windows_count) = sys::resolve_app_and_window(&sel)?;

                let mut count = 0usize;
                let mut truncated = false;

                let surface = VirtualSurface::from_selector(&sel).or_else(|| {
                    if window.window_id == 0 {
                        VirtualSurface::from_app_str(&window.app_name)
                    } else {
                        None
                    }
                });

                if let Some(vs) = surface {
                    if vs == VirtualSurface::Screen {
                        let all_wins = sys::list_windows_sync();
                        let mut children = Vec::with_capacity(all_wins.len());
                        for (z_idx, w) in all_wins.iter().enumerate() {
                            let mut flags = Vec::new();
                            if w.is_focused {
                                flags.push("focused");
                            }
                            if w.is_popup {
                                flags.push("popup");
                            }
                            let flag_suffix = if flags.is_empty() {
                                String::new()
                            } else {
                                format!(" [{}]", flags.join(","))
                            };
                            let label = if w.title.is_empty() {
                                format!(
                                    "z={z_idx} {} [id={} ({:.0},{:.0}) {:.0}x{:.0}]{flag_suffix}",
                                    w.app_name,
                                    w.window_id,
                                    w.bounds.x,
                                    w.bounds.y,
                                    w.bounds.width,
                                    w.bounds.height
                                )
                            } else {
                                format!(
                                    "z={z_idx} {}: {} [id={} ({:.0},{:.0}) {:.0}x{:.0}]{flag_suffix}",
                                    w.app_name,
                                    w.title,
                                    w.window_id,
                                    w.bounds.x,
                                    w.bounds.y,
                                    w.bounds.width,
                                    w.bounds.height
                                )
                            };
                            children.push(AxNode {
                                path: format!("screen.{z_idx}"),
                                role: "AXWindow".to_string(),
                                subrole: None,
                                title: Some(label),
                                enabled: true,
                                focused: w.is_focused,
                                bounds: Some(w.bounds),
                                ..AxNode::default()
                            });
                        }
                        count = children.len() + 1;
                        let root = AxNode {
                            path: "screen".to_string(),
                            role: "AXGroup".to_string(),
                            title: Some(window.title.clone()),
                            enabled: true,
                            bounds: Some(window.bounds),
                            children,
                            ..AxNode::default()
                        };
                        return Ok(RawAxTree {
                            app,
                            window,
                            root,
                            node_count: count,
                            truncated: false,
                            scroll_info: None,
                            menus: Vec::new(),
                            other_windows_count: None,
                        });
                    }

                    let app_elem = sys::create_ax_application(app.pid)
                        .ok_or_else(|| PlatformError::AppNotFound(app.name.clone()))?;
                    let mut menus = Vec::new();
                    let root = match vs {
                        VirtualSurface::Screen => unreachable!(),
                        VirtualSurface::Dock => sys::walk_ax_node_with_options(
                            app_elem.0,
                            "dock".to_string(),
                            0,
                            window.bounds,
                            &options,
                            &mut count,
                            &mut truncated,
                        ),
                        VirtualSurface::Desktop => {
                            let children = sys::ax_children(app_elem.0, "AXChildren");
                            // Finder exposes Desktop as a direct AXScrollArea child of AXApplication.
                            let desktop_scroll = children
                                .iter()
                                .enumerate()
                                .find(|(_, c)| {
                                    sys::ax_attr_string(c.0, "AXRole").as_deref()
                                        == Some("AXScrollArea")
                                        && sys::ax_attr_string(c.0, "AXDescription")
                                            .or_else(|| sys::ax_attr_string(c.0, "AXTitle"))
                                            .is_some_and(|d| {
                                                let l = d.to_ascii_lowercase();
                                                l.contains("desktop") || l.contains("桌面")
                                            })
                                })
                                .or_else(|| {
                                    children.iter().enumerate().find(|(_, c)| {
                                        sys::ax_attr_string(c.0, "AXRole").as_deref()
                                            == Some("AXScrollArea")
                                    })
                                });
                            if let Some((idx, scroll_elem)) = desktop_scroll {
                                sys::walk_ax_node_with_options(
                                    scroll_elem.0,
                                    format!("desktop.{idx}"),
                                    0,
                                    window.bounds,
                                    &options,
                                    &mut count,
                                    &mut truncated,
                                )
                            } else {
                                count = 1;
                                AxNode {
                                    path: "desktop".to_string(),
                                    role: "AXScrollArea".to_string(),
                                    title: Some("Desktop".to_string()),
                                    enabled: true,
                                    bounds: Some(window.bounds),
                                    ..AxNode::default()
                                }
                            }
                        }
                        VirtualSurface::MenuBar => {
                            count = 1;
                            let mut root_node = AxNode {
                                path: "menubar".to_string(),
                                role: "AXGroup".to_string(),
                                title: Some("System MenuBar".to_string()),
                                enabled: true,
                                bounds: Some(window.bounds),
                                ..AxNode::default()
                            };
                            let menu_opts = ObserveOptions {
                                max_nodes: options.max_nodes.clamp(30, 80),
                                max_depth: 2,
                                include_menus: false,
                                query: options.query.clone(),
                            };
                            if let Some(menu_bar) = sys::ax_copy_attr(app_elem.0, "AXMenuBar") {
                                let mb_node = sys::walk_ax_node_with_options(
                                    menu_bar.0,
                                    "menu".to_string(),
                                    1,
                                    window.bounds,
                                    &menu_opts,
                                    &mut count,
                                    &mut truncated,
                                );
                                extract_menus_from_ax_node(&mb_node, &mut menus);
                                root_node.children.push(mb_node);
                            }
                            // Right-side status tray extras (`AXExtrasMenuBar`) across MenuBarAgent,
                            // ControlCenter, SystemUIServer, TextInputMenuAgent, and third-party tray apps!
                            let extras_deadline = Instant::now() + Duration::from_millis(220);
                            let mut extras_group = AxNode {
                                path: "extras".to_string(),
                                role: "AXGroup".to_string(),
                                title: Some("MenuBar Extras".to_string()),
                                enabled: true,
                                bounds: Some(window.bounds),
                                ..AxNode::default()
                            };
                            for (extra_pid, owner_name) in sys::list_status_bar_extra_pids() {
                                if Instant::now() >= extras_deadline {
                                    break;
                                }
                                let Some(extra_app) = (unsafe {
                                    sys::CfOwned::new(sys::AXUIElementCreateApplication(extra_pid))
                                }) else {
                                    continue;
                                };
                                unsafe {
                                    let _ = sys::AXUIElementSetMessagingTimeout(extra_app.0, 0.08);
                                }
                                let Some(extras_bar) =
                                    sys::ax_copy_attr(extra_app.0, "AXExtrasMenuBar")
                                else {
                                    continue;
                                };
                                let mut app_items = Vec::new();
                                sys::collect_extras_menubar_items(
                                    extras_bar.0,
                                    format!("extras@{extra_pid}"),
                                    &owner_name,
                                    0,
                                    &mut app_items,
                                );
                                count += app_items.len();
                                extras_group.children.extend(app_items);
                            }
                            if !extras_group.children.is_empty() {
                                root_node.children.push(extras_group);
                            }
                            root_node
                        }
                        VirtualSurface::ControlCenter => {
                            count = 1;
                            unsafe {
                                let _ = sys::AXUIElementSetMessagingTimeout(app_elem.0, 0.25);
                            }
                            let mut root_node = AxNode {
                                path: "controlcenter".to_string(),
                                role: "AXGroup".to_string(),
                                title: Some("Control Center".to_string()),
                                enabled: true,
                                bounds: Some(window.bounds),
                                ..AxNode::default()
                            };
                            for (idx, w) in
                                sys::ax_children(app_elem.0, "AXWindows").into_iter().enumerate()
                            {
                                let win_node = sys::walk_ax_node_with_options(
                                    w.0,
                                    format!("appwin.{idx}"),
                                    1,
                                    window.bounds,
                                    &options,
                                    &mut count,
                                    &mut truncated,
                                );
                                root_node.children.push(win_node);
                            }
                            // Surface macOS Control Center status-bar items (hosted in MenuBarAgent
                            // on macOS 15+/26 and ControlCenter on macOS 13-14).
                            let mut cc_pids = vec![(app.pid, "Control Center".to_string())];
                            for entry in sys::list_running_apps_nsworkspace() {
                                if entry.bundle_id == "com.apple.MenuBarAgent"
                                    && entry.pid != app.pid
                                {
                                    cc_pids.push((entry.pid, "MenuBarAgent".to_string()));
                                }
                            }
                            for (extra_pid, owner_name) in cc_pids {
                                let Some(extra_app) = (unsafe {
                                    sys::CfOwned::new(sys::AXUIElementCreateApplication(extra_pid))
                                }) else {
                                    continue;
                                };
                                unsafe {
                                    let _ = sys::AXUIElementSetMessagingTimeout(extra_app.0, 0.15);
                                }
                                if let Some(extras_bar) =
                                    sys::ax_copy_attr(extra_app.0, "AXExtrasMenuBar")
                                {
                                    let mut items = Vec::new();
                                    sys::collect_extras_menubar_items(
                                        extras_bar.0,
                                        format!("extras@{extra_pid}"),
                                        &owner_name,
                                        0,
                                        &mut items,
                                    );
                                    count += items.len();
                                    root_node.children.extend(items);
                                }
                            }
                            root_node
                        }
                        VirtualSurface::NotificationCenter => {
                            count = 1;
                            unsafe {
                                let _ = sys::AXUIElementSetMessagingTimeout(app_elem.0, 0.25);
                            }
                            let mut root_node = AxNode {
                                path: "notificationcenter".to_string(),
                                role: "AXGroup".to_string(),
                                title: Some("Notification Center".to_string()),
                                enabled: true,
                                bounds: Some(window.bounds),
                                ..AxNode::default()
                            };
                            let ax_wins = sys::ax_children(app_elem.0, "AXWindows");
                            for (idx, w) in ax_wins.into_iter().enumerate() {
                                let win_node = sys::walk_ax_node_with_options(
                                    w.0,
                                    format!("appwin.{idx}"),
                                    1,
                                    window.bounds,
                                    &options,
                                    &mut count,
                                    &mut truncated,
                                );
                                root_node.children.push(win_node);
                            }
                            if root_node.children.is_empty()
                                && let Some(focused_win) =
                                    sys::ax_copy_attr(app_elem.0, "AXFocusedWindow")
                            {
                                let win_node = sys::walk_ax_node_with_options(
                                    focused_win.0,
                                    "0".to_string(),
                                    1,
                                    window.bounds,
                                    &options,
                                    &mut count,
                                    &mut truncated,
                                );
                                root_node.children.push(win_node);
                            }
                            root_node
                        }
                    };
                    return Ok(RawAxTree {
                        app,
                        window,
                        root,
                        node_count: count,
                        truncated,
                        scroll_info: None,
                        menus,
                        other_windows_count: None,
                    });
                }

                let app_elem = sys::create_ax_application(app.pid)
                    .ok_or_else(|| PlatformError::AppNotFound(app.name.clone()))?;
                let win_elem = sys::find_ax_window_element(app_elem.0, &window);

                #[cfg(debug_assertions)]
                if crate::engine::p0_stdio::scope().is_some() && win_elem.is_none() {
                    return Err(PlatformError::WindowNotFound("P0 window mismatch".into()));
                }
                if crate::engine::journal::managed() && win_elem.is_none() {
                    return Err(PlatformError::WindowNotFound("shared window mismatch".into()));
                }
                let is_browser = is_browser_app(&app.name, app.bundle_id.as_deref());
                if is_browser && window.window_id != 0 && !window.is_popup && win_elem.is_none() {
                    return Err(PlatformError::WindowNotFound(format!(
                        "cannot verify browser AX window {}", window.window_id
                    )));
                }
                let mut scroll_info = None;
                let mut browser_url = None;
                let mut root = if let Some(ref we) = win_elem {
                    let mut probe_visited = 0usize;
                    let mut web_areas = Vec::new();
                    sys::find_web_areas_shallow(
                        we.0,
                        "0",
                        0,
                        &mut probe_visited,
                        &mut web_areas,
                    );
                    if is_browser {
                        browser_url = sys::extract_browser_url_macos(we.0, &web_areas);
                    }
                    scroll_info =
                        sys::extract_scroll_info_macos(we.0, window.bounds, &web_areas);
                    sys::walk_window_tree_with_web_areas(
                        we.0,
                        &window,
                        &options,
                        &web_areas,
                        &mut count,
                        &mut truncated,
                    )
                } else {
                    AxNode {
                        path: "0".to_string(),
                        role: "AXWindow".to_string(),
                        title: Some(window.title.clone()),
                        enabled: true,
                        bounds: Some(window.bounds),
                        ..AxNode::default()
                    }
                };
                if is_browser && browser_url.is_none() {
                    browser_url = extract_browser_url_from_ax_tree(&root);
                }
                if browser_url.is_some() {
                    window.url = browser_url;
                }

                // Surface attached sheets, modal dialogs, popovers, and open context menus FIRST!
                let mut modal_count = 0usize;
                let mut modal_truncated = false;
                let modals = sys::collect_modal_and_popup_nodes(
                    app_elem.0,
                    win_elem.as_ref().map(|w| w.0),
                    window.bounds,
                    &options,
                    &mut modal_count,
                    &mut modal_truncated,
                );
                if !modals.is_empty() {
                    let mut combined = modals;
                    combined.append(&mut root.children);
                    root.children = combined;
                    count += modal_count;
                }

                let mut menus = Vec::new();
                if options.include_menus
                    && let Some(menu_bar) = sys::ax_copy_attr(app_elem.0, "AXMenuBar")
                {
                    let mut menu_count = 0usize;
                    let mut menu_truncated = false;
                    // Dedicated budget so `includeMenus: true` always populates top-level menus even
                    // when the main window hit `max_nodes`!
                    let menu_opts = ObserveOptions {
                        max_nodes: 120,
                        max_depth: 3,
                        include_menus: false,
                        query: None,
                    };
                    let menu_node = sys::walk_ax_node_with_options(
                        menu_bar.0,
                        "menu".to_string(),
                        1,
                        window.bounds,
                        &menu_opts,
                        &mut menu_count,
                        &mut menu_truncated,
                    );
                    extract_menus_from_ax_node(&menu_node, &mut menus);
                    root.children.push(menu_node);
                    count += menu_count;
                }

                if scroll_info.is_none() {
                    scroll_info = extract_scroll_info_from_ax_tree(&root, window.bounds);
                }

                Ok(RawAxTree {
                    app,
                    window,
                    root,
                    node_count: count,
                    truncated,
                    scroll_info,
                    menus,
                    other_windows_count: (other_windows_count > 0).then_some(other_windows_count),
                })
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (selector, options);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn capture_window_png(&self, window: &WindowInfo) -> Result<Vec<u8>, PlatformError> {
        macos_screen::capture_window_png(window).await
    }

    async fn focus_window(&self, window: &WindowInfo) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            tokio::task::spawn_blocking(move || {
                // Activate via NSRunningApplication first so macOS reliably brings background
                // apps (including Chrome/Electron windows behind Orca) to the front across spaces.
                unsafe {
                    let _ = sys::skyglide_activate_app_pid(win.pid);
                }
                let app_elem = sys::create_ax_application(win.pid)
                    .ok_or_else(|| PlatformError::AppNotFound(win.app_name.clone()))?;
                let attr = sys::cf_string("AXFrontmost");
                unsafe {
                    sys::AXUIElementSetAttributeValue(app_elem.0, attr.0, sys::kCFBooleanTrue);
                }
                if let Some(we) = sys::find_ax_window_element(app_elem.0, &win) {
                    let raise = sys::cf_string("AXRaise");
                    unsafe {
                        sys::AXUIElementPerformAction(we.0, raise.0);
                    }
                }
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn press_navigation(
        &self,
        window: &WindowInfo,
        node: &AxNode,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let window = window.clone();
            let node = node.clone();
            tokio::task::spawn_blocking(move || {
                if window.window_id == 0
                    || window.is_focused
                    || window.is_popup
                    || sys::bundle_for_pid(window.pid).as_deref() != Some("com.google.Chrome")
                {
                    return Err(PlatformError::ActionFailed(
                        "navigation identity unavailable".into(),
                    ));
                }
                let elem = sys::resolve_element_by_path(&window, &node.path)?;
                let role = sys::ax_attr_string(elem.0, "AXRole").unwrap_or_default();
                let title = sys::ax_attr_string(elem.0, "AXDescription")
                    .filter(|t| !t.trim().is_empty())
                    .or_else(|| sys::ax_attr_string(elem.0, "AXTitle"))
                    .unwrap_or_default();
                if role != node.role
                    || title.trim() != node.effective_text()
                    || node.bounds.is_none()
                    || sys::ax_attr_rect(elem.0) != node.bounds
                    || sys::ax_attr_bool(elem.0, "AXEnabled") == Some(false)
                    || !match role.as_str() {
                        "AXLink" => node.value.is_some() && sys::video_link(elem.0) == node.value,
                        "AXButton" => title == "评论",
                        "AXTab" | "AXRadioButton" => {
                            title == "作品"
                                && sys::ax_attr_bool(elem.0, "AXSelected") == Some(true)
                                && sys::ax_actions(elem.0)
                                    .iter()
                                    .any(|a| a == "AXScrollToVisible")
                        }
                        _ => false,
                    }
                {
                    return Err(PlatformError::ActionFailed(
                        "navigation target changed".into(),
                    ));
                }
                let press = sys::cf_string(if matches!(role.as_str(), "AXTab" | "AXRadioButton") {
                    "AXScrollToVisible"
                } else {
                    "AXPress"
                });
                // SAFETY: both retained CF objects live through this one action.
                if unsafe { sys::AXUIElementPerformAction(elem.0, press.0) } != 0 {
                    return Err(PlatformError::ActionFailed("navigation unconfirmed".into()));
                }
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node);
            Err(PlatformError::Unsupported("macOS only".into()))
        }
    }
    async fn ax_press(&self, window: &WindowInfo, node_path: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            let path = node_path.to_string();
            tokio::task::spawn_blocking(move || {
                let elem = sys::resolve_element_by_path(&win, &path)?;
                let press = sys::cf_string("AXPress");
                let err = unsafe { sys::AXUIElementPerformAction(elem.0, press.0) };
                if err == 0 {
                    return Ok(());
                }
                #[cfg(debug_assertions)]
                if crate::engine::p0_stdio::scope().is_some() {
                    return Err(PlatformError::ActionFailed("AXPress unconfirmed".into()));
                }
                if crate::engine::journal::managed() {
                    return Err(PlatformError::ActionFailed("AXPress unconfirmed".into()));
                }
                let confirm = sys::cf_string("AXConfirm");
                let err2 = unsafe { sys::AXUIElementPerformAction(elem.0, confirm.0) };
                if err2 == 0 {
                    Ok(())
                } else {
                    Err(PlatformError::ActionFailed(format!(
                        "AXPress/AXConfirm failed ({err}/{err2})"
                    )))
                }
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node_path);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn ax_press_or_ancestor(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<String, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            let path = node_path.to_string();
            tokio::task::spawn_blocking(move || {
                let elem = sys::resolve_element_by_path(&win, &path)?;
                sys::perform_ax_press_or_ancestor(elem)
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node_path);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn ax_press_at_position(
        &self,
        window: &WindowInfo,
        x: f64,
        y: f64,
    ) -> Result<String, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let target_pid = window.pid;
            tokio::task::spawn_blocking(move || {
                let app_elem = sys::create_ax_application(target_pid).ok_or_else(|| {
                    PlatformError::AppNotFound(format!("pid {target_pid} AXApplication"))
                })?;
                let mut hit_raw: sys::AXUIElementRef = std::ptr::null();
                let err = unsafe {
                    sys::AXUIElementCopyElementAtPosition(
                        app_elem.0,
                        x as f32,
                        y as f32,
                        &mut hit_raw,
                    )
                };
                if err != 0 || hit_raw.is_null() {
                    return Err(PlatformError::ElementNotFound(format!(
                        "no AX element at ({x:.0},{y:.0}) for pid {target_pid} (err={err})"
                    )));
                }
                let hit = sys::CfOwned(hit_raw);
                let mut hit_pid: i32 = 0;
                unsafe {
                    sys::AXUIElementGetPid(hit.0, &mut hit_pid);
                }
                if hit_pid != target_pid {
                    return Err(PlatformError::ElementNotFound(format!(
                        "AX hit-test at ({x:.0},{y:.0}) belonged to pid {hit_pid}, expected {target_pid}"
                    )));
                }
                sys::perform_ax_press_or_ancestor(hit)
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, x, y);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn press_frame_button(
        &self,
        window: &WindowInfo,
        node: &crate::engine::snapshot::IndexedElement,
        front: super::ProtectedWindow,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let (win, node) = (window.clone(), node.clone());
            tokio::task::spawn_blocking(move || {
                let denied = || PlatformError::ActionFailed("frame button changed".into());
                let elem = sys::resolve_element_by_path(&win, &node.path)?;
                let mut pid = 0;
                let owner = sys::ax_copy_attr(elem.0, "AXWindow").ok_or_else(denied)?;
                let mut owner_pid = 0;
                // SAFETY: both AX objects remain retained through the checks and single press.
                if unsafe { sys::CFGetTypeID(owner.0) != sys::AXUIElementGetTypeID() }
                    || unsafe { sys::AXUIElementGetPid(elem.0, &mut pid) } != 0
                    || pid != win.pid
                    || unsafe { sys::AXUIElementGetPid(owner.0, &mut owner_pid) } != 0
                    || owner_pid != win.pid
                    || sys::browser_window_id(owner.0) != Some(win.window_id)
                    || sys::ax_attr_string(elem.0, "AXRole").as_deref() != Some("AXButton")
                    || sys::ax_attr_string(elem.0, "AXSubrole").as_deref()
                        == Some("AXSecureTextField")
                    || sys::ax_attr_bool(elem.0, "AXEnabled") != Some(true)
                    || sys::ax_attr_rect(elem.0) != node.bounds
                    || !sys::ax_actions(elem.0).iter().any(|a| a == "AXPress")
                {
                    return Err(denied());
                }
                let title = ["AXDescription", "AXTitle", "AXPlaceholderValue"]
                    .iter()
                    .filter_map(|a| sys::ax_attr_string(elem.0, a))
                    .find(|t| !t.trim().is_empty());
                let press = sys::cf_string("AXPress");
                if title.as_deref().map(str::trim) != Some(node.label.as_str())
                    || sys::ax_attr_string(elem.0, "AXValue") != node.value
                    || !front.permits(sys::checked_focus(Instant::now()).ok(), &win)
                {
                    return Err(denied());
                }
                // SAFETY: use the same retained element. No fallback on an uncertain result.
                if unsafe { sys::AXUIElementPerformAction(elem.0, press.0) } != 0 {
                    return Err(PlatformError::ActionFailed("AXPress unconfirmed".into()));
                }
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node, front);
            Err(PlatformError::Unsupported("macOS only".into()))
        }
    }

    async fn ax_show_alternate_ui(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            let path = node_path.to_string();
            tokio::task::spawn_blocking(move || {
                let elem = sys::resolve_element_by_path(&win, &path)?;
                let action = sys::cf_string("AXShowAlternateUI");
                let err = unsafe { sys::AXUIElementPerformAction(elem.0, action.0) };
                if err == 0 {
                    Ok(())
                } else {
                    Err(PlatformError::ActionFailed(format!(
                        "AXShowAlternateUI not supported ({err})"
                    )))
                }
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node_path);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn ax_set_value(
        &self,
        window: &WindowInfo,
        node_path: &str,
        value: &str,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            let path = node_path.to_string();
            let val = value.to_string();
            tokio::task::spawn_blocking(move || {
                let elem = sys::resolve_element_by_path(&win, &path)?;
                let attr = sys::cf_string("AXValue");
                let cf_val = sys::cf_string(&val);
                let err = unsafe { sys::AXUIElementSetAttributeValue(elem.0, attr.0, cf_val.0) };
                if err == 0 {
                    Ok(())
                } else {
                    Err(PlatformError::ActionFailed(format!(
                        "AXSetAttributeValue(AXValue) failed ({err})"
                    )))
                }
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node_path, value);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn ax_set_focused(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            let path = node_path.to_string();
            tokio::task::spawn_blocking(move || {
                let elem = sys::resolve_element_by_path(&win, &path)?;
                let attr = sys::cf_string("AXFocused");
                let err = unsafe {
                    sys::AXUIElementSetAttributeValue(elem.0, attr.0, sys::kCFBooleanTrue)
                };
                if err == 0 {
                    Ok(())
                } else {
                    Err(PlatformError::ActionFailed(format!(
                        "AXSetAttributeValue(AXFocused) failed ({err})"
                    )))
                }
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node_path);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn ax_show_menu(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            let path = node_path.to_string();
            tokio::task::spawn_blocking(move || {
                let elem = sys::resolve_element_by_path(&win, &path)?;
                let action = sys::cf_string("AXShowMenu");
                let err = unsafe { sys::AXUIElementPerformAction(elem.0, action.0) };
                if err == 0 {
                    Ok(())
                } else {
                    let press = sys::cf_string("AXPress");
                    let err2 = unsafe { sys::AXUIElementPerformAction(elem.0, press.0) };
                    if err2 == 0 {
                        Ok(())
                    } else {
                        Err(PlatformError::ActionFailed(format!(
                            "AXShowMenu failed ({err}/{err2})"
                        )))
                    }
                }
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node_path);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn ax_read_value(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<Option<String>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let win = window.clone();
            let path = node_path.to_string();
            tokio::task::spawn_blocking(move || {
                let elem = sys::resolve_element_by_path(&win, &path)?;
                let role = sys::ax_attr_string(elem.0, "AXRole").unwrap_or_default();
                let subrole = sys::ax_attr_string(elem.0, "AXSubrole");
                if role == "AXSecureTextField" || subrole.as_deref() == Some("AXSecureTextField") {
                    return Ok(None);
                }
                Ok(sys::ax_attr_string(elem.0, "AXValue"))
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, node_path);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn mouse_click(
        &self,
        x: f64,
        y: f64,
        kind: ClickKind,
        pid: Option<i32>,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(move || {
                let pt = sys::CGPoint { x, y };
                let (down_type, up_type, btn, clicks) = match kind {
                    ClickKind::Single => (
                        sys::K_CG_EVENT_LEFT_MOUSE_DOWN,
                        sys::K_CG_EVENT_LEFT_MOUSE_UP,
                        sys::K_CG_MOUSE_BUTTON_LEFT,
                        1i64,
                    ),
                    ClickKind::Double => (
                        sys::K_CG_EVENT_LEFT_MOUSE_DOWN,
                        sys::K_CG_EVENT_LEFT_MOUSE_UP,
                        sys::K_CG_MOUSE_BUTTON_LEFT,
                        2i64,
                    ),
                    ClickKind::Right => (
                        sys::K_CG_EVENT_RIGHT_MOUSE_DOWN,
                        sys::K_CG_EVENT_RIGHT_MOUSE_UP,
                        sys::K_CG_MOUSE_BUTTON_RIGHT,
                        1i64,
                    ),
                };

                for click_idx in 1..=clicks {
                    unsafe {
                        let down =
                            sys::CGEventCreateMouseEvent(std::ptr::null(), down_type, pt, btn);
                        let up = sys::CGEventCreateMouseEvent(std::ptr::null(), up_type, pt, btn);
                        if down.is_null() || up.is_null() {
                            if !down.is_null() {
                                sys::CFRelease(down);
                            }
                            if !up.is_null() {
                                sys::CFRelease(up);
                            }
                            return Err(PlatformError::ActionFailed(
                                "CGEventCreateMouseEvent returned null".to_string(),
                            ));
                        }
                        sys::CGEventSetIntegerValueField(
                            down,
                            sys::K_CG_MOUSE_EVENT_CLICK_STATE,
                            click_idx,
                        );
                        sys::CGEventSetIntegerValueField(
                            up,
                            sys::K_CG_MOUSE_EVENT_CLICK_STATE,
                            click_idx,
                        );
                        if let Some(target_pid) = pid {
                            sys::CGEventPostToPid(target_pid, down);
                            sys::CGEventPostToPid(target_pid, up);
                        } else {
                            sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, down);
                            sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, up);
                        }
                        sys::CFRelease(down);
                        sys::CFRelease(up);
                    }
                }
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y, kind, pid);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn mouse_move(&self, x: f64, y: f64) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(move || unsafe {
                let ev = sys::CGEventCreateMouseEvent(
                    std::ptr::null(),
                    sys::K_CG_EVENT_MOUSE_MOVED,
                    sys::CGPoint { x, y },
                    sys::K_CG_MOUSE_BUTTON_LEFT,
                );
                if ev.is_null() {
                    return Err(PlatformError::ActionFailed("mouse move failed".to_string()));
                }
                sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, ev);
                sys::CFRelease(ev);
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn mouse_move_pid(&self, x: f64, y: f64, pid: i32) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(move || unsafe {
                let ev = sys::CGEventCreateMouseEvent(
                    std::ptr::null(),
                    sys::K_CG_EVENT_MOUSE_MOVED,
                    sys::CGPoint { x, y },
                    sys::K_CG_MOUSE_BUTTON_LEFT,
                );
                if ev.is_null() {
                    return Err(PlatformError::ActionFailed(
                        "background mouse move event creation failed".to_string(),
                    ));
                }
                sys::CGEventPostToPid(pid, ev);
                sys::CFRelease(ev);
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y, pid);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn mouse_hold(&self, x: f64, y: f64, duration_ms: u64) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let pt = sys::CGPoint { x, y };
            tokio::task::spawn_blocking(move || unsafe {
                let down = sys::CGEventCreateMouseEvent(
                    std::ptr::null(),
                    sys::K_CG_EVENT_LEFT_MOUSE_DOWN,
                    pt,
                    sys::K_CG_MOUSE_BUTTON_LEFT,
                );
                if !down.is_null() {
                    sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, down);
                    sys::CFRelease(down);
                }
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?;
            tokio::time::sleep(std::time::Duration::from_millis(duration_ms.min(5000))).await;
            tokio::task::spawn_blocking(move || unsafe {
                let up = sys::CGEventCreateMouseEvent(
                    std::ptr::null(),
                    sys::K_CG_EVENT_LEFT_MOUSE_UP,
                    pt,
                    sys::K_CG_MOUSE_BUTTON_LEFT,
                );
                if !up.is_null() {
                    sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, up);
                    sys::CFRelease(up);
                }
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?;
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y, duration_ms);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn mouse_drag(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(move || unsafe {
                let start = sys::CGPoint { x: x1, y: y1 };
                let end = sys::CGPoint { x: x2, y: y2 };
                let down = sys::CGEventCreateMouseEvent(
                    std::ptr::null(),
                    sys::K_CG_EVENT_LEFT_MOUSE_DOWN,
                    start,
                    sys::K_CG_MOUSE_BUTTON_LEFT,
                );
                let drag = sys::CGEventCreateMouseEvent(
                    std::ptr::null(),
                    sys::K_CG_EVENT_LEFT_MOUSE_DRAGGED,
                    end,
                    sys::K_CG_MOUSE_BUTTON_LEFT,
                );
                let up = sys::CGEventCreateMouseEvent(
                    std::ptr::null(),
                    sys::K_CG_EVENT_LEFT_MOUSE_UP,
                    end,
                    sys::K_CG_MOUSE_BUTTON_LEFT,
                );
                for ev in [down, drag, up] {
                    if !ev.is_null() {
                        sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, ev);
                        sys::CFRelease(ev);
                    }
                }
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x1, y1, x2, y2);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn mouse_scroll(&self, x: f64, y: f64, dx: i32, dy: i32) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let _ = self.mouse_move(x, y).await;
            tokio::task::spawn_blocking(move || unsafe {
                let ev = sys::CGEventCreateScrollWheelEvent(
                    std::ptr::null(),
                    sys::K_CG_SCROLL_EVENT_UNIT_LINE,
                    2,
                    dy,
                    dx,
                );
                if ev.is_null() {
                    return Err(PlatformError::ActionFailed(
                        "scroll event creation failed".to_string(),
                    ));
                }
                sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, ev);
                sys::CFRelease(ev);
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y, dx, dy);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn mouse_scroll_pid(
        &self,
        x: f64,
        y: f64,
        dx: i32,
        dy: i32,
        pid: i32,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(move || unsafe {
                let ev = sys::CGEventCreateScrollWheelEvent(
                    std::ptr::null(),
                    sys::K_CG_SCROLL_EVENT_UNIT_LINE,
                    2,
                    dy,
                    dx,
                );
                if ev.is_null() {
                    return Err(PlatformError::ActionFailed(
                        "background scroll event creation failed".to_string(),
                    ));
                }
                sys::CGEventSetLocation(ev, sys::CGPoint { x, y });
                sys::CGEventPostToPid(pid, ev);
                sys::CFRelease(ev);
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y, dx, dy, pid);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn type_text(&self, text: &str, pid: Option<i32>) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let utf16: Vec<u16> = text.encode_utf16().collect();
            tokio::task::spawn_blocking(move || unsafe {
                for chunk in utf16.chunks(20) {
                    let down = sys::CGEventCreateKeyboardEvent(std::ptr::null(), 0, true);
                    let up = sys::CGEventCreateKeyboardEvent(std::ptr::null(), 0, false);
                    if down.is_null() || up.is_null() {
                        if !down.is_null() {
                            sys::CFRelease(down);
                        }
                        if !up.is_null() {
                            sys::CFRelease(up);
                        }
                        return Err(PlatformError::ActionFailed(
                            "keyboard event creation failed".to_string(),
                        ));
                    }
                    sys::CGEventSetFlags(down, 0);
                    sys::CGEventSetFlags(up, 0);
                    sys::CGEventKeyboardSetUnicodeString(down, chunk.len(), chunk.as_ptr());
                    sys::CGEventKeyboardSetUnicodeString(up, chunk.len(), chunk.as_ptr());
                    if let Some(target_pid) = pid {
                        sys::CGEventPostToPid(target_pid, down);
                        sys::CGEventPostToPid(target_pid, up);
                    } else {
                        sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, down);
                        sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, up);
                    }
                    sys::CFRelease(down);
                    sys::CFRelease(up);
                }
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (text, pid);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn paste_text(&self, text: &str, pid: Option<i32>) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            use tokio::io::AsyncWriteExt;
            let mut child = tokio::process::Command::new("/usr/bin/pbcopy")
                .stdin(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| PlatformError::ActionFailed(format!("pbcopy spawn failed: {e}")))?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(text.as_bytes()).await.map_err(|e| {
                    PlatformError::ActionFailed(format!("pbcopy write failed: {e}"))
                })?;
            }
            let status = child
                .wait()
                .await
                .map_err(|e| PlatformError::ActionFailed(format!("pbcopy wait failed: {e}")))?;
            if !status.success() {
                return Err(PlatformError::ActionFailed(format!(
                    "pbcopy exited with {status}"
                )));
            }
            let cmd_v = KeyChord {
                key: "v".to_string(),
                cmd: true,
                ctrl: false,
                alt: false,
                shift: false,
            };
            self.send_key_chord(&cmd_v, pid).await
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (text, pid);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn send_key_chord(
        &self,
        chord: &KeyChord,
        pid: Option<i32>,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let keycode = sys::keycode_for_name(&chord.key).ok_or_else(|| {
                PlatformError::ActionFailed(format!("unsupported key name: {}", chord.key))
            })?;
            let mut flags = 0u64;
            if chord.cmd {
                flags |= sys::K_CG_EVENT_FLAG_MASK_COMMAND;
            }
            if chord.ctrl {
                flags |= sys::K_CG_EVENT_FLAG_MASK_CONTROL;
            }
            if chord.alt {
                flags |= sys::K_CG_EVENT_FLAG_MASK_ALTERNATE;
            }
            if chord.shift {
                flags |= sys::K_CG_EVENT_FLAG_MASK_SHIFT;
            }
            tokio::task::spawn_blocking(move || unsafe {
                let down = sys::CGEventCreateKeyboardEvent(std::ptr::null(), keycode, true);
                let up = sys::CGEventCreateKeyboardEvent(std::ptr::null(), keycode, false);
                if down.is_null() || up.is_null() {
                    if !down.is_null() {
                        sys::CFRelease(down);
                    }
                    if !up.is_null() {
                        sys::CFRelease(up);
                    }
                    return Err(PlatformError::ActionFailed(
                        "CGEventCreateKeyboardEvent failed".to_string(),
                    ));
                }
                sys::CGEventSetFlags(down, flags);
                sys::CGEventSetFlags(up, flags);
                if let Some(target_pid) = pid {
                    sys::CGEventPostToPid(target_pid, down);
                    sys::CGEventPostToPid(target_pid, up);
                } else {
                    sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, down);
                    std::thread::sleep(Duration::from_millis(12));
                    sys::CGEventPost(sys::K_CG_HID_EVENT_TAP, up);
                }
                sys::CFRelease(down);
                sys::CFRelease(up);
                Ok(())
            })
            .await
            .map_err(|e| PlatformError::ActionFailed(e.to_string()))?
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (chord, pid);
            Err(PlatformError::Unsupported("macOS only".to_string()))
        }
    }

    async fn cursor_position(&self) -> Option<(f64, f64)> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(|| unsafe {
                let ev = sys::CGEventCreate(std::ptr::null());
                if ev.is_null() {
                    return None;
                }
                let pt = sys::CGEventGetLocation(ev);
                sys::CFRelease(ev);
                Some((pt.x, pt.y))
            })
            .await
            .ok()
            .flatten()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    async fn seconds_since_last_user_mouse_move(&self) -> Option<f64> {
        #[cfg(target_os = "macos")]
        {
            tokio::task::spawn_blocking(|| unsafe {
                Some(sys::CGEventSourceSecondsSinceLastEventType(
                    sys::K_CG_EVENT_SOURCE_STATE_HID_SYSTEM,
                    sys::K_CG_EVENT_MOUSE_MOVED,
                ))
            })
            .await
            .ok()
            .flatten()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    async fn subscribe_ui_changes(&self, pid: i32) -> Result<WatchSubscription, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let notify = Arc::new(Notify::new());
            let notify_bg = Arc::clone(&notify);
            let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();

            std::thread::Builder::new()
                .name(format!("skyglide-axobs-{pid}"))
                .spawn(move || {
                    if !unsafe { sys::AXIsProcessTrusted() } {
                        return;
                    }
                    let mut obs: sys::AXObserverRef = std::ptr::null();
                    let err =
                        unsafe { sys::AXObserverCreate(pid, sys::observer_callback, &mut obs) };
                    if err != 0 || obs.is_null() {
                        return;
                    }
                    let Some(obs_owned) = sys::CfOwned::new(obs) else {
                        return;
                    };
                    let Some(app_elem) = sys::create_ax_application(pid) else {
                        return;
                    };

                    let refcon = Arc::as_ptr(&notify_bg) as *mut std::ffi::c_void;
                    let notifications = [
                        "AXValueChanged",
                        "AXUIElementDestroyed",
                        "AXCreated",
                        "AXWindowCreated",
                        "AXFocusedUIElementChanged",
                        "AXTitleChanged",
                    ];
                    for name in notifications {
                        let cf_name = sys::cf_string(name);
                        unsafe {
                            sys::AXObserverAddNotification(
                                obs_owned.0,
                                app_elem.0,
                                cf_name.0,
                                refcon,
                            );
                        }
                    }

                    unsafe {
                        let source = sys::AXObserverGetRunLoopSource(obs_owned.0);
                        if !source.is_null() {
                            let rl = sys::CFRunLoopGetCurrent();
                            sys::CFRunLoopAddSource(rl, source, sys::kCFRunLoopDefaultMode);
                            while stop_rx.try_recv().is_err() {
                                sys::CFRunLoopRunInMode(sys::kCFRunLoopDefaultMode, 0.04, true);
                            }
                        }
                    }
                    drop(notify_bg);
                })
                .map_err(|e| PlatformError::ActionFailed(format!("observer thread failed: {e}")))?;

            Ok(WatchSubscription::new(notify, Some(stop_tx)))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = pid;
            Ok(WatchSubscription::new(Arc::new(Notify::new()), None))
        }
    }
}
