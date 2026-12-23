#![windows_subsystem = "windows"]
fn main() {
    std::process::exit(revo_service::taskmgr::recover_main());
}
