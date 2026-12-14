//! Paths of the Android version (issue #13 item 9), apart from `android.rs` so that the desktop
//! tests check them too.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::path::{Path, PathBuf};

/// The shared library's file name in the APK (`crates/android`'s `[lib] name`).
pub const LIB_FILE: &str = "libuniversal_music_player.so";
/// APK 1.1: the add-on check's program in the same folder (`addonwin::probe_command()`).
pub const ADDON_PROBE_FILE: &str = "libaddonprobe.so";

/// The folder of this app's shared library, where Android also put `libffmpeg.so` and
/// `libffprobe.so` (the only place an app may run programs from), read from `/proc/self/maps`.
pub fn native_library_dir() -> Option<PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    native_library_dir_in(&maps)
}

fn native_library_dir_in(maps: &str) -> Option<PathBuf> {
    maps.lines()
        .filter_map(|l| l.split_whitespace().nth(5))
        .find(|p| p.ends_with(&format!("/{LIB_FILE}")))
        .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
}

/// The phone's shared storage (what a computer sees of it over USB).
pub const SHARED_STORAGE: &str = "/storage/emulated/0";
/// The music folder of the phone's shared storage (the first library folder of a new install).
pub const MUSIC_FOLDER: &str = "/storage/emulated/0/Music";

#[cfg(test)]
mod tests {
    #[test]
    fn the_native_library_dir_is_read_from_the_maps() {
        let maps = "7a00000000-7a00100000 r-xp 00000000 fd:05 1234  /system/lib64/libc.so\n\
                    7b00000000-7b00200000 r-xp 00000000 fd:05 5678  /data/app/~~x==/com.su2h1.ump-y==/lib/arm64/libuniversal_music_player.so\n";
        assert_eq!(
            super::native_library_dir_in(maps).unwrap(),
            std::path::PathBuf::from("/data/app/~~x==/com.su2h1.ump-y==/lib/arm64")
        );
        assert_eq!(super::native_library_dir_in("7a00-7b00 r-xp 0 0:0 1 /system/lib64/libc.so\n"), None);
    }
}
