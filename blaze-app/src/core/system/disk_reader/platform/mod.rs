pub mod disk_trait;
pub mod error;
pub use crate::core::system::disk_reader::platform::disk_trait::PlatformDisksTrait;

#[cfg(target_os = "linux")]
pub mod linux_backend;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub use crate::core::system::disk_reader::platform::linux_backend::linux::LinuxDisks as PlatformDisks;

#[cfg(target_os = "macos")]
pub use crate::core::system::disk_reader::platform::macos_backend::macos::MacosDisks as PlatformDisks;

#[cfg(target_os = "windows")]
pub use crate::core::system::disk_reader::platform::windows_backend::windows::WindowsDisks as PlatformDisks;
