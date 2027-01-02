pub mod accounts;
pub mod batch;
pub mod dsl;
mod evidence;
mod focus;
#[cfg(target_os = "macos")]
pub(crate) fn is_task_page_query(query: Option<&str>) -> bool {
    matches!(
        query,
        Some(evidence::COMMENT_QUERY | evidence::MANAGE_QUERY)
    )
}
pub(crate) mod draft;
pub mod executor;
pub mod frame_cache;
pub(crate) mod journal;
pub mod orca_bridge;
#[cfg(debug_assertions)]
pub mod p0_stdio;
mod page;
pub mod planner;
pub mod realtime;
pub mod safety;
pub mod session;
#[cfg(unix)]
pub mod shared;
pub mod snapshot;
pub mod som;
pub mod voice_bridge;
pub mod voice_presets;
pub mod workflow;
