#![windows_subsystem = "windows"]
fn main() {
    if let Some(code) = revo_service::admin::launcher_mode() {
        std::process::exit(code);
    }
    std::process::exit(revo_service::taskmgr::launcher_main());
}
