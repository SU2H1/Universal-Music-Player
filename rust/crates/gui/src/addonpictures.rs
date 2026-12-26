//! 2.56: the pictures add-ons show (a stage's or a page's `image`, the `image` of a list's row):
//! files on the computer, read by FFmpeg in up to `READERS` threads and kept as textures while
//! they are shown, and the pixels an add-on hands over itself (`addonreach::Pictures`).
//!
//! A file is read once in each of two sizes, `SMALL` for lists and `LARGE` for pictures; the
//! ones shown longest ago go once there are more than `KEEP`.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver, Sender};

use egui::{ColorImage, TextureHandle, TextureOptions};
use realhires::addonreach::Pictures;
use realhires::addonstage::Colour;

const SMALL: u32 = 320;
const LARGE: u32 = 2048;
/// How many of each size are kept.
const KEEP: (usize, usize) = (300, 12);
const READERS: usize = 3;
const MAX_FADES: usize = 100;

/// (the file, whether it is the large one)
type Key = (String, bool);

struct Slot {
    /// None: on its way, or not a picture
    texture: Option<TextureHandle>,
    /// when it was shown last
    used: u64,
}

pub struct AddonPictures {
    files: HashMap<Key, Slot>,
    waiting: Vec<Key>,
    reading: usize,
    tx: Sender<(Key, Option<ColorImage>)>,
    rx: Receiver<(Key, Option<ColorImage>)>,
    /// the pixels handed over, by add-on and name, and which of them the texture is
    pixels: HashMap<(String, String), (u64, TextureHandle)>,
    /// two pixels for each pair of colours that fade into one another
    fades: HashMap<(Colour, Colour, bool), TextureHandle>,
    tick: u64,
}

impl Default for AddonPictures {
    fn default() -> Self {
        let (tx, rx) = channel();
        AddonPictures { files: HashMap::new(), waiting: vec![], reading: 0, tx, rx, pixels: HashMap::new(), fades: HashMap::new(), tick: 0 }
    }
}

/// The picture file, no side longer than `side`.
fn read(path: &str, side: u32) -> Option<ColorImage> {
    // (only what is on the computer: FFmpeg would open an address too)
    if !std::path::Path::new(path).is_file() {
        return None;
    }
    let fit = format!("scale='min({side},iw)':'min({side},ih)':force_original_aspect_ratio=decrease");
    let mut cmd = realhires::probe::command(realhires::probe::tool("ffmpeg"));
    cmd.args(["-v", "error", "-nostdin", "-i", path, "-map", "0:v:0", "-frames:v", "1", "-vf", &fit, "-pix_fmt", "rgba", "-c:v", "png", "-f", "image2pipe", "-"]);
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let rgba = image::load_from_memory(&out.stdout).ok()?.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

impl AddonPictures {
    /// The picture file at `path`, once it was read.
    pub fn file(&mut self, ctx: &egui::Context, path: &str, large: bool) -> Option<TextureHandle> {
        self.tick += 1;
        while let Ok((key, image)) = self.rx.try_recv() {
            self.reading -= 1;
            let texture = image.map(|i| ctx.load_texture("addon-picture", i, TextureOptions::LINEAR));
            let large = key.1;
            self.files.insert(key, Slot { texture, used: self.tick });
            self.trim(large);
        }
        let key = (path.to_string(), large);
        let used = self.tick;
        let slot = self.files.entry(key.clone()).or_insert_with(|| {
            self.waiting.push(key);
            Slot { texture: None, used }
        });
        slot.used = used;
        let texture = slot.texture.clone();
        // (the ones asked for last first: they are the ones on the screen)
        while self.reading < READERS {
            let Some(key) = self.waiting.pop() else { break };
            self.reading += 1;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            let _ = std::thread::Builder::new().name("addon-picture".into()).spawn(move || {
                let image = read(&key.0, if key.1 { LARGE } else { SMALL });
                let _ = tx.send((key, image));
                ctx.request_repaint();
            });
        }
        texture
    }

    fn trim(&mut self, large: bool) {
        let keep = if large { KEEP.1 } else { KEEP.0 };
        while self.files.keys().filter(|k| k.1 == large).count() > keep {
            let oldest = self.files.iter().filter(|(k, _)| k.1 == large).min_by_key(|(_, s)| s.used).map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.waiting.retain(|w| *w != k);
                self.files.remove(&k);
            }
        }
    }

    /// The pixels `addon` handed over as `name`.
    pub fn pixels(&mut self, ctx: &egui::Context, from: &Pictures, addon: &str, name: &str) -> Option<TextureHandle> {
        let key = (addon.to_string(), name.to_string());
        let Some(p) = from.get(addon, name) else {
            self.pixels.remove(&key);
            return None;
        };
        if let Some((version, texture)) = self.pixels.get(&key) {
            if *version == p.version {
                return Some(texture.clone());
            }
        }
        let image = ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.rgba);
        let texture = match self.pixels.remove(&key) {
            Some((_, mut t)) => {
                t.set(image, TextureOptions::LINEAR);
                t
            }
            None => ctx.load_texture("addon-pixels", image, TextureOptions::LINEAR),
        };
        self.pixels.insert(key, (p.version, texture.clone()));
        Some(texture)
    }

    /// Two pixels, one of each colour, for a rectangle that fades from one to the other.
    pub fn fade(&mut self, ctx: &egui::Context, from: Colour, to: Colour, across: bool) -> TextureHandle {
        if self.fades.len() > MAX_FADES {
            self.fades.clear(); // (colours that change all the time)
        }
        let make = || {
            let image = ColorImage::from_rgba_unmultiplied(if across { [2, 1] } else { [1, 2] }, &[from, to].concat());
            ctx.load_texture("addon-fade", image, TextureOptions::LINEAR)
        };
        self.fades.entry((from, to, across)).or_insert_with(make).clone()
    }

    /// Drops the pixels an add-on took back, or whose add-on no longer runs.
    pub fn tidy(&mut self, from: &Pictures) {
        self.pixels.retain(|(addon, name), _| from.get(addon, name).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_file_is_read_once_and_only_from_the_computer() {
        let dir = std::env::temp_dir().join(format!("rhr-addonpictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a b.png").to_string_lossy().into_owned();
        image::RgbaImage::from_pixel(640, 320, image::Rgba([255, 0, 0, 255])).save(&file).unwrap();
        let ctx = egui::Context::default();
        let mut p = AddonPictures::default();
        assert!(p.file(&ctx, &file, false).is_none(), "on its way");
        p.file(&ctx, "https://example.invalid/a.png", false);
        for _ in 0..200 {
            if p.file(&ctx, &file, false).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(p.file(&ctx, &file, false).unwrap().size(), [320, 160]);
        assert_eq!((p.files.len(), p.waiting.len()), (2, 0));
        assert_eq!(read(&file, LARGE).unwrap().size, [640, 320], "never made larger");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
