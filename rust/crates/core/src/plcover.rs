//! 2.11 (issue #13 item 16, "create jacket": a playlist with a cover of its own, as the user
//! confirmed on 2026-12-03): a playlist's own picture.  It is kept as a square PNG of
//! `COVER_PX` pixels in the folder `playlist-covers` next to `player.json`, named after the
//! playlist's id, so `player.json` keeps its format.  Without one, a playlist shows the
//! covers of its songs' albums, as before.

use std::path::PathBuf;

/// The size of a playlist's own cover, in pixels.
pub const COVER_PX: u32 = 600;
/// The folder next to `player.json`.
pub const FOLDER: &str = "playlist-covers";

pub const UNREADABLE_PICTURE: &str = "That file is not a picture FFmpeg can read.";
pub const NOT_SAVED: &str = "The cover could not be saved.";
pub const FIXED_MESSAGES: [&str; 2] = [UNREADABLE_PICTURE, NOT_SAVED];

/// The folder of the playlists' own covers.
pub fn cover_dir() -> PathBuf {
    if let Some(dir) = crate::profiles::other_dir() {
        return dir.join(FOLDER); // 2.24 (item 8): beside the profile's own playlists
    }
    let player = crate::playerstate::default_path();
    player.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from(".")).join(FOLDER)
}

/// A playlist id as a file name: the id itself when it is only letters, digits, - and _
/// (the ids the app makes), else its bytes in hex.
fn file_stem(id: &str) -> String {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        id.to_string()
    } else {
        id.bytes().map(|b| format!("{b:02x}")).collect::<String>().chars().take(120).collect()
    }
}

/// Where a playlist's own cover is (whether or not it exists).
pub fn cover_file(id: &str) -> PathBuf {
    cover_dir().join(format!("{}.png", file_stem(id)))
}

/// Whether a playlist has a cover of its own.
pub fn has_cover(id: &str) -> bool {
    cover_file(id).is_file()
}

/// Make `data` (any picture FFmpeg reads) the playlist's own cover: square, `COVER_PX`
/// pixels, written through a temporary file.  The error is one of `FIXED_MESSAGES`.
pub fn save_cover(id: &str, data: &[u8]) -> Result<PathBuf, String> {
    let png = crate::covers::square_png(data, COVER_PX).ok_or_else(|| UNREADABLE_PICTURE.to_string())?;
    let file = cover_file(id);
    let dir = cover_dir();
    std::fs::create_dir_all(&dir).map_err(|_| NOT_SAVED.to_string())?;
    let tmp = dir.join(format!(".{}.tmp", file_stem(id)));
    std::fs::write(&tmp, &png).map_err(|_| NOT_SAVED.to_string())?;
    std::fs::rename(&tmp, &file).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        NOT_SAVED.to_string()
    })?;
    Ok(file)
}

/// The playlist's own cover is removed (it shows its songs' covers again); true when there was one.
pub fn remove_cover(id: &str) -> bool {
    std::fs::remove_file(cover_file(id)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_stem("18c2f3a"), "18c2f3a");
        assert_eq!(file_stem("../x"), "2e2e2f78");
        assert!(!file_stem("a/b").contains('/'));
        assert_eq!(cover_file("abc").file_name().unwrap().to_string_lossy(), "abc.png");
    }
}
