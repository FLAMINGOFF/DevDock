//! 页面可以调用的全部命令。
//!
//! 每个命令只做三件事：取得对应的数据空间、反序列化类型化参数、调用一个用例。目录归属、
//! 许可和版本都由核心重新核实。

mod catalog;
mod materials;
mod resume;
mod revisions;
mod tasks;
mod tools;
mod window;

use tauri::Wry;
use tauri::ipc::Invoke;

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        catalog::subscribe,
        catalog::overview,
        catalog::search,
        catalog::pick_root,
        catalog::pick_place,
        catalog::scan_root,
        catalog::cancel_scan,
        catalog::scan_report,
        catalog::root_usage,
        catalog::remove_root,
        catalog::register_folder,
        catalog::edit_project,
        catalog::open_project,
        catalog::set_git_access,
        catalog::get_project,
        catalog::refresh_project,
        catalog::watch_project,
        catalog::unwatch_project,
        catalog::preview_relocation,
        catalog::relocate_project,
        materials::get_material,
        materials::review_material,
        materials::attach_material,
        materials::relocate_material,
        materials::preview_file,
        revisions::worktree_status,
        revisions::local_changes,
        revisions::history,
        revisions::resolve_revision,
        revisions::compare_revisions,
        resume::save_bookmark,
        resume::delete_bookmark,
        resume::preview_resume,
        tasks::task_board,
        tasks::save_task,
        tasks::delete_task,
        tasks::prepare_run,
        tasks::start_run,
        tasks::stop_run,
        tasks::watch_run,
        tasks::active_runs,
        tasks::open_run,
        tasks::pick_tool,
        tasks::use_found_tool,
        tools::open_target,
        tools::tools,
        tools::pick_git,
        tools::reset_git,
        tools::pick_editor,
        tools::use_editor,
        tools::open_sample,
        tools::reset_sample,
        tools::open_data_folder,
        window::watch_exit,
        window::exit_shown,
        window::quit,
        window::run_in_background,
    ]
}
