#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static ALLOCATOR: revo_native::CountingAllocator = revo_native::CountingAllocator::new();

fn main() -> anyhow::Result<()> {
    ALLOCATOR.register();
    revo_native::run()
}
