//! File and folder dialogs (issue #13 item 9, the Android version).
//!
//! On the desktop these are rfd's dialogs, unchanged. Android has no such dialogs for an app's
//! own files, so there the same builder answers every pick with nothing (`None`) until the
//! Android version's own file browser takes their place.

#[cfg(not(target_os = "android"))]
pub use rfd::FileDialog;

#[cfg(target_os = "android")]
pub use android::FileDialog;

#[cfg(target_os = "android")]
mod android {
    use std::path::{Path, PathBuf};

    /// rfd's builder, as far as the app uses it.
    #[derive(Default)]
    pub struct FileDialog {
        _title: String,
    }

    impl FileDialog {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn add_filter(self, _name: impl Into<String>, _extensions: &[impl ToString]) -> Self {
            self
        }
        pub fn set_directory<P: AsRef<Path>>(self, _path: P) -> Self {
            self
        }
        pub fn set_file_name(self, _name: impl Into<String>) -> Self {
            self
        }
        pub fn set_title(mut self, title: impl Into<String>) -> Self {
            self._title = title.into();
            self
        }
        pub fn pick_file(self) -> Option<PathBuf> {
            None
        }
        pub fn pick_files(self) -> Option<Vec<PathBuf>> {
            None
        }
        pub fn pick_folder(self) -> Option<PathBuf> {
            None
        }
        pub fn save_file(self) -> Option<PathBuf> {
            None
        }
    }
}
