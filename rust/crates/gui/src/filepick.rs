//! File and folder dialogs (issue #13 item 9, the Android version).
//!
//! On the desktop these are rfd's dialogs, unchanged. Android has no such dialogs that give an
//! app a path, so there the same builder answers as follows: a file to save goes into the
//! phone's Download folder under the name the app proposes (a name that is taken gets " (2)"),
//! and a file to open is not offered yet: the pick answers nothing, and the player says so
//! (`take_notice()`). Folders are chosen in the app's own window (`folderbrowse::folder()`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(not(target_os = "android"))]
pub use rfd::FileDialog;

#[cfg(target_os = "android")]
pub use android::FileDialog;

/// What a dialog that Android lacks has to tell the user: a title and a sentence, shown once
/// by the player (`Player::windows()`).
static NOTICE: Mutex<Option<(String, String)>> = Mutex::new(None);

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn notice(title: String, text: String) {
    *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = Some((title, text));
}

/// The notice of the last dialog that Android lacks, once.
pub fn take_notice() -> Option<(String, String)> {
    NOTICE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Where a file named `name` is saved in `dir`: the name itself, else "name (2).ext" and so on,
/// so a file already there is never replaced.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|c| !c.exists()).unwrap()
}

#[cfg(target_os = "android")]
mod android {
    use std::path::{Path, PathBuf};

    use realhires::tr;

    /// rfd's builder, as far as the app uses it.
    #[derive(Default)]
    pub struct FileDialog {
        file_name: String,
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
        pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.file_name = name.into();
            self
        }
        pub fn set_title(self, _title: impl Into<String>) -> Self {
            self
        }
        fn not_offered() {
            super::notice(
                tr!("Not in the Android version yet").to_string(),
                tr!("Choosing a file on the phone is not offered in the Android version yet. Copy the file to the computer version of the app, or put it beside your songs.")
                    .to_string(),
            );
        }
        pub fn pick_file(self) -> Option<PathBuf> {
            Self::not_offered();
            None
        }
        pub fn pick_files(self) -> Option<Vec<PathBuf>> {
            Self::not_offered();
            None
        }
        pub fn pick_folder(self) -> Option<PathBuf> {
            // every folder button goes through folderbrowse::folder(); this is never reached
            None
        }
        /// The phone's Download folder, under the proposed name.
        pub fn save_file(self) -> Option<PathBuf> {
            let dir = Path::new(crate::androidpaths::SHARED_STORAGE).join("Download");
            let name = if self.file_name.trim().is_empty() { "Universal Music Player export".to_string() } else { self.file_name };
            if std::fs::create_dir_all(&dir).is_err() {
                return None;
            }
            let path = super::free_path(&dir, &name);
            super::notice(
                tr!("Saved in Download").to_string(),
                tr!("The file goes into the phone's Download folder as {name}.", name = realhires::paths::file_name(&path.to_string_lossy())).to_string(),
            );
            Some(path)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_saved_file_never_replaces_one_9() {
        let dir = std::env::temp_dir().join(format!("rhr-filepick9-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::free_path(&dir, "Hi-Res.json"), dir.join("Hi-Res.json"));
        std::fs::write(dir.join("Hi-Res.json"), "{}").unwrap();
        assert_eq!(super::free_path(&dir, "Hi-Res.json"), dir.join("Hi-Res (2).json"));
        std::fs::write(dir.join("Hi-Res (2).json"), "{}").unwrap();
        assert_eq!(super::free_path(&dir, "Hi-Res.json"), dir.join("Hi-Res (3).json"));
        std::fs::write(dir.join("cover"), "").unwrap();
        assert_eq!(super::free_path(&dir, "cover"), dir.join("cover (2)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
