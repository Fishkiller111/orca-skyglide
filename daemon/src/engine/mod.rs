pub mod accounts;
pub mod batch;
pub mod dsl;
mod evidence;
#[cfg(target_os = "macos")]
pub(crate) fn is_task_page_query(query: Option<&str>) -> bool {
    matches!(
        query,
        Some(evidence::COMMENT_QUERY | evidence::MANAGE_QUERY)
    )
}
pub mod executor;
pub mod frame_cache;
pub mod orca_bridge;
pub mod planner;
pub mod realtime;
pub mod safety;
pub mod session;
pub mod snapshot;
pub mod som;
pub mod voice_bridge;
pub mod voice_presets;
pub mod workflow;
