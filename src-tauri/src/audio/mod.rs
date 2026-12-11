pub mod beep;
pub mod capture;
pub mod levels;
pub mod resample;
#[cfg(target_os = "macos")]
mod voice_macos;
#[cfg(target_os = "windows")]
mod voice_windows;
pub mod wav;
