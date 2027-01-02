use crate::engine::dsl::clean_target_with_hint;
use crate::platform::macos_ocr::OcrObservation;
use crate::platform::{
    AppInfo, AxNode, BackgroundLaunchOutcome, ClickKind, DiscoveredAppInfo, KeyChord,
    ObserveOptions, PermissionStatus, PlatformDriver, PlatformError, RawAxTree, Rect,
    TargetSelector, VirtualSurface, WatchSubscription, WindowInfo, app_aliases_for,
    app_name_matches, canonical_open_name, dock_spatial_bonus, extract_menus_from_ax_node,
    extract_scroll_info_from_ax_tree, score_app_name, select_best_window, walk_and_prune_ax_tree,
};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{Notify, RwLock};

#[derive(Debug, Clone)]
pub struct RecordedAction {
    pub kind: String,
    pub target: String,
    pub detail: String,
    pub at: Instant,
}

#[derive(Debug, Clone)]
pub struct MockWindowState {
    pub app: AppInfo,
    pub window: WindowInfo,
    pub root: AxNode,
    pub menu_bar: Option<AxNode>,
}

#[derive(Debug, Default)]
pub struct MockDesktopState {
    pub windows: Vec<MockWindowState>,
    pub deny_accessibility: bool,
    pub fail_reads_after_action: bool,
    pub lose_focus_on_launch_readback: bool,
    /// A previous layout for exactly one observation. Actions see the current tree.
    pub first_layout: Option<(u32, AxNode)>,
    pub simulated_memory_pressure: bool,
    pub navigation_windows: Vec<u32>,
    pub cursor: (f64, f64),
    pub seconds_since_mouse_move: f64,
    pub actions: Vec<RecordedAction>,
    pub dialog_on_press_label: Option<(String, AxNode)>,
    pub mismatch_field_label: Option<(String, String)>,
    pub active_menu_for_item: Option<String>,
    pub deleted_items: Vec<String>,
    pub clipboard: String,
    pub custom_png_by_window: HashMap<u32, Vec<u8>>,
    pub mock_ocr_by_window: HashMap<u32, Vec<OcrObservation>>,
    pub ocr_calls: usize,
    pub installed_apps: Vec<(String, String)>,
}

pub struct MockPlatformDriver {
    pub state: Arc<RwLock<MockDesktopState>>,
    pub notify: Arc<Notify>,
}

impl Default for MockPlatformDriver {
    fn default() -> Self {
        Self::with_demo_desktop()
    }
}

impl MockPlatformDriver {
    pub fn new(state: MockDesktopState) -> Self {
        Self {
            state: Arc::new(RwLock::new(state)),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn with_demo_desktop() -> Self {
        let settings_root = AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            title: Some("Workspace Settings".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 100.0,
                y: 80.0,
                width: 900.0,
                height: 640.0,
            }),
            children: vec![
                AxNode {
                    path: "0.0".to_string(),
                    role: "AXTabGroup".to_string(),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 120.0,
                        y: 110.0,
                        width: 860.0,
                        height: 40.0,
                    }),
                    children: vec![
                        AxNode {
                            path: "0.0.0".to_string(),
                            role: "AXRadioButton".to_string(),
                            title: Some("General".to_string()),
                            value: Some("1".to_string()),
                            enabled: true,
                            selected: true,
                            bounds: Some(Rect {
                                x: 130.0,
                                y: 115.0,
                                width: 100.0,
                                height: 28.0,
                            }),
                            actions: vec!["AXPress".to_string()],
                            ..AxNode::default()
                        },
                        AxNode {
                            path: "0.0.1".to_string(),
                            role: "AXRadioButton".to_string(),
                            title: Some("Network".to_string()),
                            value: Some("0".to_string()),
                            enabled: true,
                            bounds: Some(Rect {
                                x: 240.0,
                                y: 115.0,
                                width: 100.0,
                                height: 28.0,
                            }),
                            actions: vec!["AXPress".to_string()],
                            ..AxNode::default()
                        },
                    ],
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.1".to_string(),
                    role: "AXTextField".to_string(),
                    label: Some("Project Name".to_string()),
                    value: Some("Alpha".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 140.0,
                        y: 180.0,
                        width: 320.0,
                        height: 30.0,
                    }),
                    actions: vec!["AXConfirm".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.2".to_string(),
                    role: "AXTextField".to_string(),
                    label: Some("Endpoint URL".to_string()),
                    value: Some("https://old.local".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 140.0,
                        y: 230.0,
                        width: 320.0,
                        height: 30.0,
                    }),
                    actions: vec!["AXConfirm".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.3".to_string(),
                    role: "AXSecureTextField".to_string(),
                    label: Some("Master Password".to_string()),
                    secure: true,
                    enabled: true,
                    bounds: Some(Rect {
                        x: 140.0,
                        y: 280.0,
                        width: 320.0,
                        height: 30.0,
                    }),
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.4".to_string(),
                    role: "AXCheckBox".to_string(),
                    title: Some("Auto Sync".to_string()),
                    value: Some("0".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 140.0,
                        y: 330.0,
                        width: 180.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.5".to_string(),
                    role: "AXCheckBox".to_string(),
                    title: Some("Telemetry".to_string()),
                    value: Some("1".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 140.0,
                        y: 365.0,
                        width: 180.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.6".to_string(),
                    role: "AXButton".to_string(),
                    title: Some("Apply Changes".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 140.0,
                        y: 420.0,
                        width: 140.0,
                        height: 34.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.7".to_string(),
                    role: "AXButton".to_string(),
                    title: Some("Delete Account".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 310.0,
                        y: 420.0,
                        width: 140.0,
                        height: 34.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
            ],
            ..AxNode::default()
        };

        let settings_menu = AxNode {
            path: "menu".to_string(),
            role: "AXMenuBar".to_string(),
            enabled: true,
            children: vec![AxNode {
                path: "menu.0".to_string(),
                role: "AXMenuBarItem".to_string(),
                title: Some("File".to_string()),
                enabled: true,
                children: vec![AxNode {
                    path: "menu.0.0".to_string(),
                    role: "AXMenuItem".to_string(),
                    title: Some("Export Diagnostics".to_string()),
                    enabled: true,
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                }],
                ..AxNode::default()
            }],
            ..AxNode::default()
        };

        let notes_root = AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            title: Some("Release Notes".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 150.0,
                y: 120.0,
                width: 720.0,
                height: 520.0,
            }),
            children: vec![AxNode {
                path: "0.0".to_string(),
                role: "AXTextArea".to_string(),
                label: Some("Document Body".to_string()),
                value: Some("Version: 0.0.9\nStatus: draft\nOwner: SkyGlide".to_string()),
                enabled: true,
                bounds: Some(Rect {
                    x: 160.0,
                    y: 160.0,
                    width: 700.0,
                    height: 460.0,
                }),
                ..AxNode::default()
            }],
            ..AxNode::default()
        };

        let table_root = AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            title: Some("Users Table".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 80.0,
                y: 90.0,
                width: 820.0,
                height: 540.0,
            }),
            children: vec![AxNode {
                path: "0.0".to_string(),
                role: "AXTable".to_string(),
                label: Some("Members".to_string()),
                enabled: true,
                children: vec![
                    AxNode {
                        path: "0.0.0".to_string(),
                        role: "AXRow".to_string(),
                        enabled: true,
                        children: vec![
                            AxNode {
                                path: "0.0.0.0".to_string(),
                                role: "AXStaticText".to_string(),
                                value: Some("Alice".to_string()),
                                enabled: true,
                                ..AxNode::default()
                            },
                            AxNode {
                                path: "0.0.0.1".to_string(),
                                role: "AXStaticText".to_string(),
                                value: Some("Admin".to_string()),
                                enabled: true,
                                ..AxNode::default()
                            },
                            AxNode {
                                path: "0.0.0.2".to_string(),
                                role: "AXButton".to_string(),
                                title: Some("More for Alice".to_string()),
                                enabled: true,
                                actions: vec!["AXShowMenu".to_string(), "AXPress".to_string()],
                                ..AxNode::default()
                            },
                        ],
                        ..AxNode::default()
                    },
                    AxNode {
                        path: "0.0.1".to_string(),
                        role: "AXRow".to_string(),
                        enabled: true,
                        children: vec![
                            AxNode {
                                path: "0.0.1.0".to_string(),
                                role: "AXStaticText".to_string(),
                                value: Some("Bob".to_string()),
                                enabled: true,
                                ..AxNode::default()
                            },
                            AxNode {
                                path: "0.0.1.1".to_string(),
                                role: "AXStaticText".to_string(),
                                value: Some("Editor".to_string()),
                                enabled: true,
                                ..AxNode::default()
                            },
                            AxNode {
                                path: "0.0.1.2".to_string(),
                                role: "AXButton".to_string(),
                                title: Some("More for Bob".to_string()),
                                enabled: true,
                                actions: vec!["AXShowMenu".to_string(), "AXPress".to_string()],
                                ..AxNode::default()
                            },
                        ],
                        ..AxNode::default()
                    },
                ],
                ..AxNode::default()
            }],
            ..AxNode::default()
        };

        let canvas_root = AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            title: Some("Design Canvas".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 50.0,
                y: 50.0,
                width: 1200.0,
                height: 800.0,
            }),
            children: vec![],
            ..AxNode::default()
        };

        let dock_root = AxNode {
            path: "dock".to_string(),
            role: "AXApplication".to_string(),
            title: Some("Dock".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            }),
            children: vec![AxNode {
                path: "dock.0".to_string(),
                role: "AXList".to_string(),
                enabled: true,
                bounds: Some(Rect {
                    x: 420.0,
                    y: 836.0,
                    width: 600.0,
                    height: 64.0,
                }),
                children: vec![
                    AxNode {
                        path: "dock.0.0".to_string(),
                        role: "AXDockItem".to_string(),
                        subrole: Some("AXApplicationDockItem".to_string()),
                        title: Some("Finder".to_string()),
                        enabled: true,
                        bounds: Some(Rect {
                            x: 440.0,
                            y: 840.0,
                            width: 56.0,
                            height: 56.0,
                        }),
                        actions: vec!["AXPress".to_string(), "AXShowMenu".to_string()],
                        ..AxNode::default()
                    },
                    AxNode {
                        path: "dock.0.1".to_string(),
                        role: "AXDockItem".to_string(),
                        subrole: Some("AXApplicationDockItem".to_string()),
                        title: Some("Unity".to_string()),
                        enabled: true,
                        bounds: Some(Rect {
                            x: 620.0,
                            y: 840.0,
                            width: 64.0,
                            height: 64.0,
                        }),
                        actions: vec!["AXPress".to_string(), "AXShowMenu".to_string()],
                        ..AxNode::default()
                    },
                    AxNode {
                        path: "dock.0.2".to_string(),
                        role: "AXDockItem".to_string(),
                        subrole: Some("AXApplicationDockItem".to_string()),
                        title: Some("Safari".to_string()),
                        enabled: true,
                        bounds: Some(Rect {
                            x: 700.0,
                            y: 840.0,
                            width: 56.0,
                            height: 56.0,
                        }),
                        actions: vec!["AXPress".to_string(), "AXShowMenu".to_string()],
                        ..AxNode::default()
                    },
                ],
                ..AxNode::default()
            }],
            ..AxNode::default()
        };

        let desktop_root = AxNode {
            path: "desktop.0".to_string(),
            role: "AXScrollArea".to_string(),
            label: Some("desktop".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            }),
            children: vec![AxNode {
                path: "desktop.0.0".to_string(),
                role: "AXGroup".to_string(),
                title: Some("Notes.txt".to_string()),
                enabled: true,
                bounds: Some(Rect {
                    x: 1320.0,
                    y: 60.0,
                    width: 80.0,
                    height: 80.0,
                }),
                actions: vec!["AXPress".to_string()],
                ..AxNode::default()
            }],
            ..AxNode::default()
        };

        let menubar_root = AxNode {
            path: "menubar".to_string(),
            role: "AXGroup".to_string(),
            title: Some("System MenuBar".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            }),
            children: vec![
                AxNode {
                    path: "menu.0".to_string(),
                    role: "AXMenuBarItem".to_string(),
                    title: Some("File".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 60.0,
                        y: 0.0,
                        width: 40.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "extras@2004.0".to_string(),
                    role: "AXMenuBarItem".to_string(),
                    title: Some("Wi-Fi".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 1260.0,
                        y: 0.0,
                        width: 28.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "extras@2004.1".to_string(),
                    role: "AXMenuBarItem".to_string(),
                    title: Some("Battery".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 1295.0,
                        y: 0.0,
                        width: 32.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "menu.1".to_string(),
                    role: "AXMenuBarItem".to_string(),
                    title: Some("Spotlight".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 1350.0,
                        y: 0.0,
                        width: 30.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
            ],
            ..AxNode::default()
        };

        let control_center_root = AxNode {
            path: "controlcenter".to_string(),
            role: "AXGroup".to_string(),
            title: Some("Control Center".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            }),
            children: vec![
                AxNode {
                    path: "extras@2004.0".to_string(),
                    role: "AXMenuBarItem".to_string(),
                    title: Some("Wi-Fi".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 1260.0,
                        y: 0.0,
                        width: 28.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "extras@2004.1".to_string(),
                    role: "AXMenuBarItem".to_string(),
                    title: Some("Control Center".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 1330.0,
                        y: 0.0,
                        width: 28.0,
                        height: 24.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
            ],
            ..AxNode::default()
        };

        let notification_center_root = AxNode {
            path: "notificationcenter".to_string(),
            role: "AXGroup".to_string(),
            title: Some("Notification Center".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            }),
            children: vec![AxNode {
                path: "appwin.0.0".to_string(),
                role: "AXStaticText".to_string(),
                title: Some("No New Notifications".to_string()),
                enabled: true,
                bounds: Some(Rect {
                    x: 1120.0,
                    y: 40.0,
                    width: 300.0,
                    height: 30.0,
                }),
                ..AxNode::default()
            }],
            ..AxNode::default()
        };

        let windows = vec![
            MockWindowState {
                app: AppInfo {
                    pid: 1001,
                    name: "Acme Settings".to_string(),
                    bundle_id: Some("com.acme.settings".to_string()),
                    is_active: true,
                },
                window: WindowInfo {
                    window_id: 5001,
                    pid: 1001,
                    app_name: "Acme Settings".to_string(),
                    title: "Workspace Settings".to_string(),
                    bounds: Rect {
                        x: 100.0,
                        y: 80.0,
                        width: 900.0,
                        height: 640.0,
                    },
                    is_on_screen: true,
                    is_focused: true,
                    ..WindowInfo::default()
                },
                root: settings_root,
                menu_bar: Some(settings_menu),
            },
            MockWindowState {
                app: AppInfo {
                    pid: 1002,
                    name: "Notes".to_string(),
                    bundle_id: Some("com.apple.Notes".to_string()),
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 5002,
                    pid: 1002,
                    app_name: "Notes".to_string(),
                    title: "Release Notes".to_string(),
                    bounds: Rect {
                        x: 150.0,
                        y: 120.0,
                        width: 720.0,
                        height: 520.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: notes_root,
                menu_bar: None,
            },
            MockWindowState {
                app: AppInfo {
                    pid: 1003,
                    name: "Inventory".to_string(),
                    bundle_id: Some("com.acme.inventory".to_string()),
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 5003,
                    pid: 1003,
                    app_name: "Inventory".to_string(),
                    title: "Users Table".to_string(),
                    bounds: Rect {
                        x: 80.0,
                        y: 90.0,
                        width: 820.0,
                        height: 540.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: table_root,
                menu_bar: None,
            },
            MockWindowState {
                app: AppInfo {
                    pid: 1004,
                    name: "CanvasStudio".to_string(),
                    bundle_id: Some("com.acme.canvas".to_string()),
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 5004,
                    pid: 1004,
                    app_name: "CanvasStudio".to_string(),
                    title: "Design Canvas".to_string(),
                    bounds: Rect {
                        x: 50.0,
                        y: 50.0,
                        width: 1200.0,
                        height: 800.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: canvas_root,
                menu_bar: None,
            },
            MockWindowState {
                app: AppInfo {
                    pid: 2001,
                    name: "Dock".to_string(),
                    bundle_id: Some("com.apple.dock".to_string()),
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 9001,
                    pid: 2001,
                    app_name: "Dock".to_string(),
                    title: "Dock".to_string(),
                    bounds: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1440.0,
                        height: 900.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: dock_root,
                menu_bar: None,
            },
            MockWindowState {
                app: AppInfo {
                    pid: 2002,
                    name: "Desktop".to_string(),
                    bundle_id: Some("com.apple.finder".to_string()),
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 9002,
                    pid: 2002,
                    app_name: "Desktop".to_string(),
                    title: "Desktop".to_string(),
                    bounds: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1440.0,
                        height: 900.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: desktop_root,
                menu_bar: None,
            },
            MockWindowState {
                app: AppInfo {
                    pid: 2003,
                    name: "MenuBar".to_string(),
                    bundle_id: None,
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 9003,
                    pid: 2003,
                    app_name: "MenuBar".to_string(),
                    title: "System MenuBar".to_string(),
                    bounds: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1440.0,
                        height: 900.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: menubar_root,
                menu_bar: None,
            },
            MockWindowState {
                app: AppInfo {
                    pid: 2004,
                    name: "ControlCenter".to_string(),
                    bundle_id: Some("com.apple.controlcenter".to_string()),
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 9004,
                    pid: 2004,
                    app_name: "ControlCenter".to_string(),
                    title: "Control Center".to_string(),
                    bounds: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1440.0,
                        height: 900.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: control_center_root,
                menu_bar: None,
            },
            MockWindowState {
                app: AppInfo {
                    pid: 2005,
                    name: "NotificationCenter".to_string(),
                    bundle_id: Some("com.apple.notificationcenterui".to_string()),
                    is_active: false,
                },
                window: WindowInfo {
                    window_id: 9005,
                    pid: 2005,
                    app_name: "NotificationCenter".to_string(),
                    title: "Notification Center".to_string(),
                    bounds: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1440.0,
                        height: 900.0,
                    },
                    is_on_screen: true,
                    is_focused: false,
                    ..WindowInfo::default()
                },
                root: notification_center_root,
                menu_bar: None,
            },
        ];

        Self::new(MockDesktopState {
            windows,
            cursor: (200.0, 200.0),
            seconds_since_mouse_move: 12.0,
            installed_apps: vec![
                ("Safari".to_string(), "/Applications/Safari.app".to_string()),
                (
                    "Calculator".to_string(),
                    "/System/Applications/Calculator.app".to_string(),
                ),
            ],
            ..MockDesktopState::default()
        })
    }

    pub async fn simulate_human_mouse_move(&self, x: f64, y: f64) {
        let mut st = self.state.write().await;
        st.cursor = (x, y);
        st.seconds_since_mouse_move = 0.01;
    }

    pub async fn recorded_actions(&self) -> Vec<RecordedAction> {
        self.state.read().await.actions.clone()
    }

    fn find_node_mut<'a>(root: &'a mut AxNode, path: &str) -> Option<&'a mut AxNode> {
        if root.path == path {
            return Some(root);
        }
        for child in &mut root.children {
            if let Some(found) = Self::find_node_mut(child, path) {
                return Some(found);
            }
        }
        None
    }

    fn find_node<'a>(root: &'a AxNode, path: &str) -> Option<&'a AxNode> {
        if root.path == path {
            return Some(root);
        }
        for child in &root.children {
            if let Some(found) = Self::find_node(child, path) {
                return Some(found);
            }
        }
        None
    }

    pub fn find_node_at_point(root: &AxNode, x: f64, y: f64) -> Option<&AxNode> {
        for child in root.children.iter().rev() {
            if let Some(found) = Self::find_node_at_point(child, x, y) {
                return Some(found);
            }
        }
        if root.role != "AXWindow" && root.bounds.is_some_and(|b| b.contains_point(x, y)) {
            return Some(root);
        }
        None
    }

    fn find_pressable_ancestor_path(root: &AxNode, target_path: &str) -> Option<String> {
        let mut chain: Vec<(&str, &str, &[String])> = Vec::new();
        fn collect<'a>(
            node: &'a AxNode,
            target_path: &str,
            chain: &mut Vec<(&'a str, &'a str, &'a [String])>,
        ) -> bool {
            chain.push((&node.path, &node.role, &node.actions));
            if node.path == target_path {
                return true;
            }
            for child in &node.children {
                if collect(child, target_path, chain) {
                    return true;
                }
            }
            chain.pop();
            false
        }
        if !collect(root, target_path, &mut chain) {
            return None;
        }
        for (path, role, actions) in chain.iter().rev().take(5) {
            if *role == "AXWindow" {
                break;
            }
            if *role != "AXStaticText" && actions.iter().any(|a| a == "AXPress" || a == "AXConfirm")
            {
                return Some((*path).to_string());
            }
        }
        None
    }
}

#[async_trait]
impl PlatformDriver for MockPlatformDriver {
    async fn permissions(&self) -> PermissionStatus {
        PermissionStatus {
            accessibility_trusted: !self.state.read().await.deny_accessibility,
            screen_recording_granted: true,
            platform: "mock-macos".to_string(),
        }
    }

    async fn list_apps(&self, query: Option<&str>) -> Result<Vec<AppInfo>, PlatformError> {
        let st = self.state.read().await;
        let mut by_pid: HashMap<i32, AppInfo> = HashMap::new();
        for w in &st.windows {
            if matches!(w.app.name.as_str(), "Dock" | "Desktop" | "MenuBar") {
                continue;
            }
            by_pid.entry(w.app.pid).or_insert_with(|| w.app.clone());
        }
        let mut apps: Vec<AppInfo> = by_pid.into_values().collect();
        if let Some(q) = query {
            let needle = q.trim().to_ascii_lowercase();
            if !needle.is_empty() {
                apps.retain(|a| {
                    app_name_matches(&a.name, &needle)
                        || a.bundle_id
                            .as_deref()
                            .is_some_and(|b| b.to_ascii_lowercase().contains(&needle))
                });
            }
        }
        apps.sort_by(|a, b| b.is_active.cmp(&a.is_active).then(a.name.cmp(&b.name)));
        Ok(apps)
    }

    async fn discover_apps(
        &self,
        query: Option<&str>,
        include_installed: bool,
    ) -> Result<Vec<DiscoveredAppInfo>, PlatformError> {
        let q_trimmed = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let expand_all = include_installed || q_trimmed.is_some();

        let running = self.list_apps(None).await?;
        let dock_items = self
            .list_dock_items()
            .await
            .map(|(_, items)| items)
            .unwrap_or_default();
        let installed = self.state.read().await.installed_apps.clone();

        let mut by_key: HashMap<String, DiscoveredAppInfo> = HashMap::new();
        for app in running {
            by_key.insert(
                app.name.to_ascii_lowercase(),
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
        for item in &dock_items {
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
        if expand_all {
            for (name, path) in installed {
                let key = name.to_ascii_lowercase();
                if let Some(existing) = by_key.get_mut(&key) {
                    if existing.path.is_none() {
                        existing.path = Some(path);
                    }
                } else {
                    by_key.insert(
                        key,
                        DiscoveredAppInfo {
                            name,
                            running: false,
                            pid: None,
                            bundle_id: None,
                            path: Some(path),
                            on_dock: false,
                            dock_bounds: None,
                            is_active: None,
                        },
                    );
                }
            }
        }

        let mut results: Vec<DiscoveredAppInfo> = by_key.into_values().collect();
        if let Some(ref raw_q) = q_trimmed {
            let cleaned = clean_target_with_hint(raw_q);
            let cq = if cleaned.target.is_empty() {
                raw_q.as_str()
            } else {
                cleaned.target.as_str()
            };
            let ql = cq.to_ascii_lowercase();
            let aliases = app_aliases_for(cq);
            let matches_meta = |text: &str| {
                let tl = text.to_ascii_lowercase();
                (!ql.is_empty() && tl.contains(&ql))
                    || aliases
                        .iter()
                        .any(|al| tl.contains(&al.to_ascii_lowercase()))
            };
            let mut scored: Vec<(u32, u32, DiscoveredAppInfo)> = results
                .into_iter()
                .filter_map(|a| {
                    let mut base = score_app_name(&a.name, cq);
                    if cq != raw_q.as_str() {
                        base = base.max(score_app_name(&a.name, raw_q));
                    }
                    if base == 0
                        && (a.bundle_id.as_deref().is_some_and(matches_meta)
                            || a.path.as_deref().is_some_and(matches_meta))
                    {
                        base = 250;
                    }
                    if base == 0 {
                        return None;
                    }
                    let total = base
                        + dock_spatial_bonus(a.on_dock, cleaned.hint)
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
                    .then(a.name.cmp(&b.name))
            });
        }
        Ok(results)
    }

    async fn launch_app_by_open(&self, app_or_path: &str) -> Result<String, PlatformError> {
        let trimmed = app_or_path.trim();
        let open_arg = if trimmed.starts_with('/') || trimmed.ends_with(".app") {
            trimmed.to_string()
        } else {
            canonical_open_name(trimmed)
        };
        let mut st = self.state.write().await;
        let known = st.installed_apps.iter().any(|(name, path)| {
            path == &open_arg
                || name.eq_ignore_ascii_case(&open_arg)
                || score_app_name(name, &open_arg) >= 800
        }) || st.windows.iter().any(|w| {
            !matches!(w.app.name.as_str(), "Dock" | "Desktop" | "MenuBar")
                && (w.app.name.eq_ignore_ascii_case(&open_arg)
                    || score_app_name(&w.app.name, &open_arg) >= 800)
        });
        if !known {
            return Err(PlatformError::ActionFailed(format!(
                "open failed for `{open_arg}`: Unable to find application named `{open_arg}`"
            )));
        }
        st.actions.push(RecordedAction {
            kind: "launch_open".to_string(),
            target: open_arg.clone(),
            detail: "open".to_string(),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(format!("mock opened {open_arg}"))
    }

    async fn launch_app_with_url(
        &self,
        app_or_path: &str,
        url: &str,
    ) -> Result<String, PlatformError> {
        let valid_url = crate::platform::validate_launch_url(url)?;
        let trimmed = app_or_path.trim();
        let open_arg = if trimmed.starts_with('/') || trimmed.ends_with(".app") {
            trimmed.to_string()
        } else {
            canonical_open_name(trimmed)
        };
        let mut st = self.state.write().await;
        let known = st.installed_apps.iter().any(|(name, path)| {
            path == &open_arg
                || name.eq_ignore_ascii_case(&open_arg)
                || score_app_name(name, &open_arg) >= 800
        }) || st.windows.iter().any(|w| {
            !matches!(w.app.name.as_str(), "Dock" | "Desktop" | "MenuBar")
                && (w.app.name.eq_ignore_ascii_case(&open_arg)
                    || score_app_name(&w.app.name, &open_arg) >= 800)
        });
        if !known {
            return Err(PlatformError::ActionFailed(format!(
                "open failed for `{open_arg}`: Unable to find application named `{open_arg}`"
            )));
        }
        // Update matching window's URL & focus so mock tests can verify navigation immediately!
        let app_match_name = std::path::Path::new(&open_arg)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| open_arg.starts_with('/') || open_arg.ends_with(".app"))
            .unwrap_or(&open_arg);
        for w in st.windows.iter_mut() {
            if !matches!(w.app.name.as_str(), "Dock" | "Desktop" | "MenuBar")
                && (w.app.name.eq_ignore_ascii_case(app_match_name)
                    || score_app_name(&w.app.name, app_match_name) >= 800)
            {
                w.window.url = Some(valid_url.clone());
                w.window.is_focused = true;
                w.app.is_active = true;
            }
        }
        st.actions.push(RecordedAction {
            kind: "launch_open_url".to_string(),
            target: open_arg.clone(),
            detail: valid_url.clone(),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(format!("mock opened -a {open_arg} {valid_url}"))
    }

    async fn launch_app_background(
        &self,
        app_or_path: &str,
        bundle_id: Option<&str>,
        url: Option<&str>,
        new_window: bool,
    ) -> Result<BackgroundLaunchOutcome, PlatformError> {
        let valid_url = match url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(u) => Some(crate::platform::validate_launch_url(u)?),
            None => None,
        };
        let trimmed = app_or_path.trim();
        let open_arg = if trimmed.starts_with('/') || trimmed.ends_with(".app") {
            trimmed.to_string()
        } else {
            canonical_open_name(trimmed)
        };
        let mut st = self.state.write().await;
        let known = st.installed_apps.iter().any(|(name, path)| {
            path == &open_arg
                || name.eq_ignore_ascii_case(&open_arg)
                || score_app_name(name, &open_arg) >= 800
        }) || st.windows.iter().any(|w| {
            if w.app.name == "Dock" {
                w.root.children.iter().any(|c| {
                    c.title.as_deref().is_some_and(|t| {
                        t.eq_ignore_ascii_case(&open_arg) || score_app_name(t, &open_arg) >= 800
                    })
                })
            } else {
                !matches!(w.app.name.as_str(), "Desktop" | "MenuBar")
                    && (w.app.name.eq_ignore_ascii_case(&open_arg)
                        || score_app_name(&w.app.name, &open_arg) >= 800
                        || (bundle_id.is_some() && w.app.bundle_id.as_deref() == bundle_id))
            }
        });
        if !known {
            return Err(PlatformError::ActionFailed(format!(
                "background launch failed for `{open_arg}`: application bundle not found"
            )));
        }

        let app_match_name = std::path::Path::new(&open_arg)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| open_arg.starts_with('/') || open_arg.ends_with(".app"))
            .unwrap_or(&open_arg);

        let mut target_pid: Option<i32> = None;
        if new_window {
            let max_wid = st
                .windows
                .iter()
                .map(|w| w.window.window_id)
                .max()
                .unwrap_or(5000);
            let existing = st
                .windows
                .iter()
                .find(|w| {
                    !matches!(w.app.name.as_str(), "Dock" | "Desktop" | "MenuBar")
                        && (w.app.name.eq_ignore_ascii_case(app_match_name)
                            || score_app_name(&w.app.name, app_match_name) >= 800)
                })
                .cloned();
            let (app_info, base_bounds) = if let Some(ex) = existing {
                let mut a = ex.app.clone();
                a.is_active = false;
                (a, ex.window.bounds)
            } else {
                let next_pid = st.windows.iter().map(|w| w.app.pid).max().unwrap_or(3000) + 1;
                (
                    AppInfo {
                        pid: next_pid,
                        name: app_match_name.to_string(),
                        bundle_id: bundle_id.map(ToString::to_string),
                        is_active: false,
                    },
                    Rect {
                        x: 120.0,
                        y: 90.0,
                        width: 1080.0,
                        height: 760.0,
                    },
                )
            };
            target_pid = Some(app_info.pid);
            let new_wid = max_wid + 1;
            let title = valid_url
                .as_deref()
                .map(|u| format!("{} - {u}", app_info.name))
                .unwrap_or_else(|| format!("{} Window {new_wid}", app_info.name));
            st.windows.push(MockWindowState {
                app: app_info.clone(),
                window: WindowInfo {
                    window_id: new_wid,
                    pid: app_info.pid,
                    app_name: app_info.name.clone(),
                    title: title.clone(),
                    bounds: base_bounds,
                    is_on_screen: true,
                    is_focused: false,
                    url: valid_url.clone(),
                    ..WindowInfo::default()
                },
                root: AxNode {
                    path: "0".to_string(),
                    role: "AXWindow".to_string(),
                    title: Some(title),
                    enabled: true,
                    bounds: Some(base_bounds),
                    children: vec![],
                    ..AxNode::default()
                },
                menu_bar: None,
            });
        } else {
            for w in st.windows.iter_mut() {
                if !matches!(w.app.name.as_str(), "Dock" | "Desktop" | "MenuBar")
                    && (w.app.name.eq_ignore_ascii_case(app_match_name)
                        || score_app_name(&w.app.name, app_match_name) >= 800)
                {
                    target_pid = Some(w.app.pid);
                    if let Some(ref u) = valid_url {
                        w.window.url = Some(u.clone());
                    }
                    // STRICT NO-FOREGROUND CONTRACT: NEVER flip `is_focused` or `is_active`!
                }
            }
        }

        st.actions.push(RecordedAction {
            kind: "launch_background".to_string(),
            target: open_arg.clone(),
            detail: format!("url={valid_url:?},new_window={new_window}"),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(BackgroundLaunchOutcome {
            detail: format!(
                "mock background launched {open_arg}{}",
                if new_window { " (new_window)" } else { "" }
            ),
            pid: target_pid,
            focus_preserved: true,
        })
    }

    async fn frontmost_pid(&self) -> Option<i32> {
        let st = self.state.read().await;
        st.windows
            .iter()
            .find(|w| w.app.is_active)
            .map(|w| w.app.pid)
    }

    async fn restore_frontmost_pid(&self, pid: i32) -> bool {
        let mut st = self.state.write().await;
        let mut found = false;
        for w in &mut st.windows {
            let active = w.app.pid == pid;
            w.app.is_active = active;
            if active {
                found = true;
            }
        }
        found
    }

    async fn list_windows(
        &self,
        selector: &TargetSelector,
    ) -> Result<Vec<WindowInfo>, PlatformError> {
        let st = self.state.read().await;
        let requested_surface = VirtualSurface::from_selector(selector);
        if requested_surface == Some(VirtualSurface::Screen) {
            return Ok(vec![WindowInfo {
                window_id: 0,
                pid: 0,
                app_name: "Screen".to_string(),
                title: "Full Screen (1440x900)".to_string(),
                bounds: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 1440.0,
                    height: 900.0,
                },
                is_on_screen: true,
                is_focused: true,
                window_layer: 0,
                is_popup: false,
                url: None,
            }]);
        }
        let list = st
            .windows
            .iter()
            .filter(|mw| {
                if let Some(surface) = requested_surface {
                    return mw.app.name == surface.canonical_name();
                }
                if selector.pid.is_none()
                    && selector.window_id.is_none()
                    && matches!(
                        mw.app.name.as_str(),
                        "Dock" | "Desktop" | "MenuBar" | "ControlCenter" | "NotificationCenter"
                    )
                {
                    return false;
                }
                if let Some(pid) = selector.pid
                    && mw.window.pid != pid
                {
                    return false;
                }
                if let Some(wid) = selector.window_id
                    && mw.window.window_id != wid
                {
                    return false;
                }
                if let Some(b) = selector.bundle_id.as_deref()
                    && mw.app.bundle_id.as_deref() != Some(b)
                {
                    return false;
                }
                if let Some(app_q) = selector.app.as_deref() {
                    let q = app_q.trim().to_ascii_lowercase();
                    if !q.is_empty() && !mw.app.name.to_ascii_lowercase().contains(&q) {
                        return false;
                    }
                }
                if let Some(win_q) = selector.window.as_deref() {
                    let q = win_q.trim().to_ascii_lowercase();
                    if !q.is_empty() && !mw.window.title.to_ascii_lowercase().contains(&q) {
                        return false;
                    }
                }
                true
            })
            .map(|mw| mw.window.clone())
            .collect();
        Ok(list)
    }

    async fn observe_tree(
        &self,
        selector: &TargetSelector,
        options: ObserveOptions,
    ) -> Result<RawAxTree, PlatformError> {
        {
            let s = self.state.read().await;
            if s.deny_accessibility {
                return Err(PlatformError::AccessibilityDenied);
            }
            if s.simulated_memory_pressure || (s.fail_reads_after_action && !s.actions.is_empty()) {
                return Err(PlatformError::ActionFailed("synthetic read failure".into()));
            }
        }
        if VirtualSurface::from_selector(selector) == Some(VirtualSurface::Screen) {
            let st = self.state.read().await;
            let screen_bounds = Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            };
            let visible: Vec<&WindowInfo> = st
                .windows
                .iter()
                .filter(|mw| {
                    !matches!(
                        mw.app.name.as_str(),
                        "Dock" | "Desktop" | "MenuBar" | "ControlCenter" | "NotificationCenter"
                    )
                })
                .map(|mw| &mw.window)
                .collect();
            let children: Vec<AxNode> = visible
                .iter()
                .enumerate()
                .map(|(z_idx, w)| {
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
                    AxNode {
                        path: format!("screen.{z_idx}"),
                        role: "AXWindow".to_string(),
                        subrole: if w.is_popup {
                            Some("AXDialog".to_string())
                        } else {
                            None
                        },
                        title: Some(format!(
                            "z={z_idx} {}: {} [id={} ({:.0},{:.0}) {:.0}x{:.0}]{flag_suffix}",
                            w.app_name,
                            w.title,
                            w.window_id,
                            w.bounds.x,
                            w.bounds.y,
                            w.bounds.width,
                            w.bounds.height
                        )),
                        enabled: true,
                        focused: w.is_focused,
                        bounds: Some(w.bounds),
                        ..AxNode::default()
                    }
                })
                .collect();
            let node_count = children.len() + 1;
            return Ok(RawAxTree {
                app: AppInfo {
                    pid: 0,
                    name: "Screen".to_string(),
                    bundle_id: None,
                    is_active: true,
                },
                window: WindowInfo {
                    window_id: 0,
                    pid: 0,
                    app_name: "Screen".to_string(),
                    title: "Full Screen (1440x900)".to_string(),
                    bounds: screen_bounds,
                    is_on_screen: true,
                    is_focused: true,
                    window_layer: 0,
                    is_popup: false,
                    url: None,
                },
                root: AxNode {
                    path: "screen".to_string(),
                    role: "AXGroup".to_string(),
                    title: Some("Full Screen (1440x900)".to_string()),
                    enabled: true,
                    bounds: Some(screen_bounds),
                    children,
                    ..AxNode::default()
                },
                node_count,
                truncated: false,
                scroll_info: None,
                menus: Vec::new(),
                other_windows_count: None,
            });
        }

        let windows = self.list_windows(selector).await?;
        let mut st = self.state.write().await;
        if st.lose_focus_on_launch_readback
            && st
                .actions
                .last()
                .is_some_and(|a| a.kind == "launch_background")
        {
            st.lose_focus_on_launch_readback = false;
            for w in &mut st.windows {
                w.window.is_focused = false;
            }
        }
        let all_regular_windows: Vec<WindowInfo> = st
            .windows
            .iter()
            .filter(|mw| {
                !matches!(
                    mw.app.name.as_str(),
                    "Dock" | "Desktop" | "MenuBar" | "ControlCenter" | "NotificationCenter"
                )
            })
            .map(|mw| mw.window.clone())
            .collect();

        let (chosen, other_windows_count) = if VirtualSurface::from_selector(selector).is_some() {
            let first = windows.first().cloned().ok_or_else(|| {
                PlatformError::WindowNotFound("mock window not found".to_string())
            })?;
            (first, 0)
        } else {
            select_best_window(&all_regular_windows, selector)
                .or_else(|| windows.first().cloned().map(|w| (w, 0)))
                .ok_or_else(|| PlatformError::WindowNotFound("mock window not found".to_string()))?
        };
        let target_wid = chosen.window_id;
        let first = if st
            .first_layout
            .as_ref()
            .is_some_and(|(id, _)| *id == target_wid)
        {
            st.first_layout.take().map(|(_, root)| root)
        } else {
            None
        };

        let mw = st
            .windows
            .iter()
            .find(|w| w.window.window_id == target_wid)
            .ok_or_else(|| PlatformError::WindowNotFound("mock window missing".to_string()))?;

        let mut full_root = first.unwrap_or_else(|| mw.root.clone());
        let mut menus = Vec::new();
        if options.include_menus
            && let Some(mb) = &mw.menu_bar
        {
            extract_menus_from_ax_node(mb, &mut menus);
            full_root.children.push(mb.clone());
        }
        let scroll_info = extract_scroll_info_from_ax_tree(&full_root, mw.window.bounds);
        let (root, node_count, truncated) =
            walk_and_prune_ax_tree(&full_root, mw.window.bounds, &options);
        Ok(RawAxTree {
            app: mw.app.clone(),
            window: mw.window.clone(),
            root,
            node_count,
            truncated,
            scroll_info,
            menus,
            other_windows_count: (other_windows_count > 0).then_some(other_windows_count),
        })
    }

    async fn capture_window_png(&self, window: &WindowInfo) -> Result<Vec<u8>, PlatformError> {
        if let Some(custom) = self
            .state
            .read()
            .await
            .custom_png_by_window
            .get(&window.window_id)
        {
            return Ok(custom.clone());
        }
        // Deterministic 160x120 solid dark-slate PNG for SoM annotation & tile diff tests.
        crate::engine::som::make_solid_png(160, 120, [24, 30, 44, 255])
            .map_err(PlatformError::ActionFailed)
    }

    async fn ocr_window(&self, window: &WindowInfo) -> Result<Vec<OcrObservation>, PlatformError> {
        let mut st = self.state.write().await;
        st.ocr_calls += 1;
        if let Some(obs) = st.mock_ocr_by_window.get(&window.window_id) {
            return Ok(obs.clone());
        }
        let custom_png = st.custom_png_by_window.get(&window.window_id).cloned();
        drop(st);
        if let Some(png) = custom_png {
            return crate::platform::macos_ocr::recognize_image_bytes(&png).await;
        }
        Ok(Vec::new())
    }

    async fn focus_window(&self, window: &WindowInfo) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        for mw in &mut st.windows {
            let is_target = mw.window.window_id == window.window_id;
            mw.window.is_focused = is_target;
            mw.app.is_active = mw.app.pid == window.pid;
        }
        st.actions.push(RecordedAction {
            kind: "focus".to_string(),
            target: window.title.clone(),
            detail: format!("wid={}", window.window_id),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn press_frame_button(
        &self,
        window: &WindowInfo,
        node: &crate::engine::snapshot::IndexedElement,
        front: super::ProtectedWindow,
    ) -> Result<(), PlatformError> {
        let mut state = self.state.write().await;
        let mut focused = state
            .windows
            .iter()
            .filter(|w| w.app.is_active && w.window.is_focused);
        let live = focused.next().map(|w| (w.app.pid, w.window.window_id));
        let denied = || PlatformError::ActionFailed("frame button changed".into());
        if focused.next().is_some() || !front.permits(live, window) || state.deny_accessibility {
            return Err(denied());
        }
        let w = state
            .windows
            .iter_mut()
            .find(|w| {
                w.window.window_id == window.window_id
                    && w.window.pid == window.pid
                    && !w.window.is_focused
                    && w.window.is_on_screen
                    && !w.window.is_popup
            })
            .ok_or_else(denied)?;
        let el = Self::find_node_mut(&mut w.root, &node.path).ok_or_else(denied)?;
        if el.role != "AXButton"
            || el.effective_text() != node.label
            || el.bounds != node.bounds
            || el.value != node.value
            || !el.enabled
            || el.is_secure()
            || !el.actions.iter().any(|v| v == "AXPress")
        {
            return Err(denied());
        }
        state.actions.push(RecordedAction {
            kind: "press".into(),
            target: node.label.clone(),
            detail: node.path.clone(),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn press_navigation(
        &self,
        window: &WindowInfo,
        node: &AxNode,
    ) -> Result<(), PlatformError> {
        self.state
            .write()
            .await
            .navigation_windows
            .push(window.window_id);
        if matches!(node.role.as_str(), "AXTab" | "AXRadioButton") {
            let mut s = self.state.write().await;
            let w = s
                .windows
                .iter_mut()
                .find(|w| w.window.window_id == window.window_id)
                .ok_or_else(|| PlatformError::WindowNotFound("mock".into()))?;
            let area = w
                .root
                .children
                .iter_mut()
                .find(|n| n.role == "AXWebArea")
                .ok_or_else(|| PlatformError::ElementNotFound("web area".into()))?;
            area.bounds = Some(window.bounds);
            return Ok(());
        }
        self.ax_press(window, &node.path).await
    }

    async fn ax_press(&self, window: &WindowInfo, node_path: &str) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        let dialog_trigger = st.dialog_on_press_label.clone();
        let mw = st
            .windows
            .iter_mut()
            .find(|w| w.window.window_id == window.window_id)
            .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;

        let label = {
            let node = if node_path.starts_with("menu") {
                mw.menu_bar
                    .as_mut()
                    .and_then(|mb| Self::find_node_mut(mb, node_path))
            } else {
                Self::find_node_mut(&mut mw.root, node_path)
            }
            .ok_or_else(|| PlatformError::ElementNotFound(node_path.to_string()))?;

            if node.role == "AXCheckBox" {
                let next = if node.value.as_deref() == Some("1") {
                    "0"
                } else {
                    "1"
                };
                node.value = Some(next.to_string());
            } else if node.role == "AXRadioButton" {
                node.value = Some("1".to_string());
                node.selected = true;
            }
            node.display_label()
        };

        // Close modal dialog if pressing "Dismiss" or "OK" inside a dialog
        if label.eq_ignore_ascii_case("dismiss") || label.eq_ignore_ascii_case("confirm modal") {
            mw.root
                .children
                .retain(|c| c.role != "AXSheet" && c.role != "AXDialog");
        }

        // Handle context menu actions (e.g., "Archive" / "Promote")
        if label.eq_ignore_ascii_case("archive") || label.eq_ignore_ascii_case("promote") {
            mw.root.children.retain(|c| c.role != "AXMenu");
            mw.root.children.push(AxNode {
                path: format!("0.banner.{}", mw.root.children.len()),
                role: "AXStaticText".to_string(),
                value: Some(format!("{label} applied")),
                enabled: true,
                ..AxNode::default()
            });
        }

        // Trigger configured unexpected modal dialog if matching
        if let Some((trigger_label, dialog_node)) = dialog_trigger
            && label.eq_ignore_ascii_case(&trigger_label)
        {
            mw.root.children.push(dialog_node);
            st.dialog_on_press_label = None;
        }

        st.actions.push(RecordedAction {
            kind: "press".to_string(),
            target: label,
            detail: node_path.to_string(),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn ax_press_or_ancestor(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<String, PlatformError> {
        let resolved_path = {
            let st = self.state.read().await;
            let mw = st
                .windows
                .iter()
                .find(|w| w.window.window_id == window.window_id)
                .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;
            if node_path.starts_with("menu") {
                node_path.to_string()
            } else {
                Self::find_pressable_ancestor_path(&mw.root, node_path)
                    .unwrap_or_else(|| node_path.to_string())
            }
        };
        let used_ancestor = resolved_path != node_path;
        self.ax_press(window, &resolved_path).await?;
        Ok(if used_ancestor {
            format!("ax_press_ancestor({resolved_path})")
        } else {
            "ax_press".to_string()
        })
    }

    async fn ax_press_at_position(
        &self,
        window: &WindowInfo,
        x: f64,
        y: f64,
    ) -> Result<String, PlatformError> {
        let hit_path = {
            let st = self.state.read().await;
            let mw = st
                .windows
                .iter()
                .find(|w| w.window.window_id == window.window_id)
                .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;
            let node = Self::find_node_at_point(&mw.root, x, y).ok_or_else(|| {
                PlatformError::ElementNotFound(format!("no mock AX node at ({x:.0},{y:.0})"))
            })?;
            Self::find_pressable_ancestor_path(&mw.root, &node.path).ok_or_else(|| {
                PlatformError::ActionFailed(format!(
                    "mock AX node `{}` at ({x:.0},{y:.0}) has no pressable ancestor",
                    node.path
                ))
            })?
        };
        self.ax_press(window, &hit_path).await?;
        Ok(format!("ax_hit_test({hit_path})"))
    }

    async fn ax_set_value(
        &self,
        window: &WindowInfo,
        node_path: &str,
        value: &str,
    ) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        let mismatch = st.mismatch_field_label.clone();
        let mw = st
            .windows
            .iter_mut()
            .find(|w| w.window.window_id == window.window_id)
            .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;

        let node = Self::find_node_mut(&mut mw.root, node_path)
            .ok_or_else(|| PlatformError::ElementNotFound(node_path.to_string()))?;
        let label = node.display_label();
        let actual_value = if let Some((mlabel, forced)) = mismatch
            && label.eq_ignore_ascii_case(&mlabel)
        {
            forced
        } else {
            value.to_string()
        };
        node.value = Some(actual_value);
        st.actions.push(RecordedAction {
            kind: "set_value".to_string(),
            target: label,
            detail: value.to_string(),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn ax_set_focused(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        let mw = st
            .windows
            .iter_mut()
            .find(|w| w.window.window_id == window.window_id)
            .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;
        let node = Self::find_node_mut(&mut mw.root, node_path)
            .ok_or_else(|| PlatformError::ElementNotFound(node_path.to_string()))?;
        node.focused = true;
        let label = node.display_label();
        st.actions.push(RecordedAction {
            kind: "focus_elem".to_string(),
            target: label,
            detail: node_path.to_string(),
            at: Instant::now(),
        });
        Ok(())
    }

    async fn ax_show_menu(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        let mw = st
            .windows
            .iter_mut()
            .find(|w| w.window.window_id == window.window_id)
            .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;
        let label = Self::find_node(&mw.root, node_path)
            .map(AxNode::display_label)
            .ok_or_else(|| PlatformError::ElementNotFound(node_path.to_string()))?;

        // Attach a synthetic AXMenu to root so follow-up menu item press works
        mw.root.children.retain(|c| c.role != "AXMenu");
        mw.root.children.push(AxNode {
            path: "0.ctxmenu".to_string(),
            role: "AXMenu".to_string(),
            title: Some(format!("Menu for {label}")),
            enabled: true,
            children: vec![
                AxNode {
                    path: "0.ctxmenu.0".to_string(),
                    role: "AXMenuItem".to_string(),
                    title: Some("Promote".to_string()),
                    enabled: true,
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.ctxmenu.1".to_string(),
                    role: "AXMenuItem".to_string(),
                    title: Some("Archive".to_string()),
                    enabled: true,
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
            ],
            ..AxNode::default()
        });
        st.active_menu_for_item = Some(label.clone());
        st.actions.push(RecordedAction {
            kind: "show_menu".to_string(),
            target: label,
            detail: node_path.to_string(),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn ax_read_value(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<Option<String>, PlatformError> {
        let st = self.state.read().await;
        let mw = st
            .windows
            .iter()
            .find(|w| w.window.window_id == window.window_id)
            .ok_or_else(|| PlatformError::WindowNotFound(window.title.clone()))?;
        let node = Self::find_node(&mw.root, node_path)
            .ok_or_else(|| PlatformError::ElementNotFound(node_path.to_string()))?;
        if node.is_secure() {
            Ok(None)
        } else {
            Ok(node.value.clone())
        }
    }

    async fn mouse_click(
        &self,
        x: f64,
        y: f64,
        kind: ClickKind,
        pid: Option<i32>,
    ) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        // STRICT NO-FOREGROUND CONTRACT: PID-targeted background clicks NEVER move physical cursor!
        if pid.is_none() {
            st.cursor = (x, y);
        }
        st.actions.push(RecordedAction {
            kind: format!("click_{kind:?}").to_ascii_lowercase(),
            target: format!("{x:.0},{y:.0}"),
            detail: format!("pid={pid:?}"),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn mouse_move(&self, x: f64, y: f64) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        st.cursor = (x, y);
        st.actions.push(RecordedAction {
            kind: "move".to_string(),
            target: format!("{x:.0},{y:.0}"),
            detail: String::new(),
            at: Instant::now(),
        });
        Ok(())
    }

    async fn mouse_move_pid(&self, x: f64, y: f64, pid: i32) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        // Background hover NEVER warps physical cursor!
        st.actions.push(RecordedAction {
            kind: "move_pid".to_string(),
            target: format!("{x:.0},{y:.0}"),
            detail: format!("pid={pid}"),
            at: Instant::now(),
        });
        Ok(())
    }

    async fn mouse_hold(&self, x: f64, y: f64, duration_ms: u64) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        st.cursor = (x, y);
        st.actions.push(RecordedAction {
            kind: "hold".to_string(),
            target: format!("{x:.0},{y:.0}"),
            detail: format!("{duration_ms}ms"),
            at: Instant::now(),
        });
        Ok(())
    }

    async fn mouse_drag(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        st.cursor = (x2, y2);
        st.actions.push(RecordedAction {
            kind: "drag".to_string(),
            target: format!("{x1:.0},{y1:.0}->{x2:.0},{y2:.0}"),
            detail: String::new(),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn mouse_scroll(&self, x: f64, y: f64, dx: i32, dy: i32) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        st.cursor = (x, y);
        st.actions.push(RecordedAction {
            kind: "scroll".to_string(),
            target: format!("{x:.0},{y:.0}"),
            detail: format!("dx={dx},dy={dy}"),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn mouse_scroll_pid(
        &self,
        x: f64,
        y: f64,
        dx: i32,
        dy: i32,
        pid: i32,
    ) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        // Background scroll NEVER warps physical cursor!
        st.actions.push(RecordedAction {
            kind: "scroll_pid".to_string(),
            target: format!("{x:.0},{y:.0}"),
            detail: format!("dx={dx},dy={dy},pid={pid}"),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn type_text(&self, text: &str, pid: Option<i32>) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        st.actions.push(RecordedAction {
            kind: "type".to_string(),
            target: "focused".to_string(),
            detail: format!("{text} [pid={pid:?}]"),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn paste_text(&self, text: &str, pid: Option<i32>) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        st.clipboard = text.to_string();
        st.actions.push(RecordedAction {
            kind: "paste".to_string(),
            target: "focused".to_string(),
            detail: format!("{text} [pid={pid:?}]"),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn send_key_chord(
        &self,
        chord: &KeyChord,
        pid: Option<i32>,
    ) -> Result<(), PlatformError> {
        let mut st = self.state.write().await;
        st.actions.push(RecordedAction {
            kind: "key".to_string(),
            target: chord.canonical(),
            detail: format!("pid={pid:?}"),
            at: Instant::now(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn cursor_position(&self) -> Option<(f64, f64)> {
        Some(self.state.read().await.cursor)
    }

    async fn seconds_since_last_user_mouse_move(&self) -> Option<f64> {
        Some(self.state.read().await.seconds_since_mouse_move)
    }

    async fn subscribe_ui_changes(&self, _pid: i32) -> Result<WatchSubscription, PlatformError> {
        Ok(WatchSubscription::new(Arc::clone(&self.notify), None))
    }
}
