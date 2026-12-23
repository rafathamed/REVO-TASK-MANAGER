//! Platform adapters own native window, activation and shell integration.
#[cfg(target_os = "windows")]
mod collation;
#[cfg(target_os = "windows")]
mod regional;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(crate) use windows::*;

/// Registers platform-specific collation and regional format providers with
/// `revo_view_logic`.
pub(crate) fn register_view_providers() {
    #[cfg(target_os = "windows")]
    {
        revo_view_logic::collation::set_provider(collation::Win32CollationProvider);
        revo_view_logic::regional::set_provider(regional::Win32RegionalProvider);
    }
}
