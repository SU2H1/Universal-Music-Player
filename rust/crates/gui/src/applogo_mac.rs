//! The app's logo on macOS (`applogo`): the Dock's picture and the icon of the `.app`.

use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSBitmapImageRep, NSDeviceRGBColorSpace, NSImage, NSWorkspace, NSWorkspaceIconCreationOptions};
use objc2_foundation::{NSSize, NSString};

/// The `.app` that `exe` is in (`<app>/Contents/MacOS/<exe>`).
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let app = exe.parent()?.parent()?.parent()?;
    app.extension().is_some_and(|e| e == "app").then(|| app.to_path_buf())
}

/// The picture for AppKit, from its pixels: some macOS versions load an arbitrary libpng for a
/// PNG and crash (egui issue 7155).
fn image_of(img: &image::RgbaImage) -> Option<Retained<NSImage>> {
    let (w, h) = (img.width() as isize, img.height() as isize);
    // SAFETY: without planes of ours AppKit allocates the pixels, w * 4 bytes for each of the h
    // rows, which are then filled
    let rep = unsafe {
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            w,
            h,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            w * 4,
            32,
        )?;
        let to = rep.bitmapData();
        if to.is_null() {
            return None;
        }
        // AppKit's pixels have their colours multiplied by the opacity
        for (i, p) in img.pixels().enumerate() {
            let [r, g, b, a] = p.0;
            let m = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            std::ptr::copy_nonoverlapping([m(r), m(g), m(b), a].as_ptr(), to.add(i * 4), 4);
        }
        rep
    };
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(w as f64, h as f64));
    image.addRepresentation(&rep);
    Some(image)
}

/// Show the picture in the Dock while the app is open.
pub fn set_dock_icon(img: &image::RgbaImage) {
    if let (Some(mtm), Some(image)) = (MainThreadMarker::new(), image_of(img)) {
        // SAFETY: an image is given
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

/// Give a file or folder the picture as its icon in Finder, or with None its own again; false
/// when macOS refuses.
pub fn set_file_icon(path: &Path, img: Option<&image::RgbaImage>) -> bool {
    let image = match img.map(image_of) {
        Some(None) => return false,
        Some(image) => image,
        None => None,
    };
    let path = NSString::from_str(&path.to_string_lossy());
    NSWorkspace::sharedWorkspace().setIcon_forFile_options(image.as_deref(), &path, NSWorkspaceIconCreationOptions(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_gets_the_logo_and_its_own_icon_back() {
        let tmp = std::env::temp_dir().join(format!("rhr-logo-mac-{}", std::process::id()));
        let app = tmp.join("Player.app");
        let exe = app.join("Contents").join("MacOS").join("player");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        assert_eq!(bundle_of(&exe).as_deref(), Some(app.as_path()));
        assert_eq!(bundle_of(Path::new("/usr/local/bin/player")), None);
        let img = image::load_from_memory(crate::applogo::ORIGINAL).unwrap().to_rgba8();
        assert!(set_file_icon(&app, Some(&img)));
        assert!(app.join("Icon\r").exists());
        assert!(set_file_icon(&app, None));
        assert!(!app.join("Icon\r").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
