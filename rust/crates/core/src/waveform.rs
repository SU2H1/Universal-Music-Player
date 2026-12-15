//! Android 1.3.0 (the user's ask of 2026-12-15, "Implement this to default", with a picture of
//! a waveform seek bar): the shape of a song for the phone's full-screen player, how loud it is
//! over its length in `POINTS` steps (0..=255), measured once with FFmpeg and kept in the table
//! `waveforms` of library.sqlite with the file's size and time, so a changed file is measured
//! again.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

/// The steps of a song's shape, from its start to its end.
pub const POINTS: usize = 240;
/// The rate the song is decoded at (one channel): enough for its loudness, little work.
pub const RATE: u32 = 8000;
/// The samples of one block whose loudness is measured (a quarter of a second).
const BLOCK: usize = RATE as usize / 4;
/// The quietest a step is drawn above nothing, below the song's loudest step (dB).
pub const RANGE_DB: f64 = 36.0;

/// The FFmpeg arguments (after the program): the song's first audio stream as one channel of
/// 32-bit floats at `RATE` Hz.
pub fn decode_args(path: &str) -> Vec<String> {
    let mut a: Vec<String> = ["-v", "error", "-nostdin", "-threads", "1", "-i"].iter().map(|s| s.to_string()).collect();
    a.push(path.to_string());
    for s in ["-map", "0:a:0", "-vn", "-ac", "1", "-ar"] {
        a.push(s.to_string());
    }
    a.push(RATE.to_string());
    for s in ["-f", "f32le", "-acodec", "pcm_f32le", "-"] {
        a.push(s.to_string());
    }
    a
}

/// The loudness (RMS) of each block of samples, fed as they are decoded.
#[derive(Default)]
pub struct Blocks {
    sum: f64,
    n: usize,
    pub rms: Vec<f32>,
}

impl Blocks {
    pub fn push(&mut self, s: f32) {
        let s = if s.is_finite() { s as f64 } else { 0.0 };
        self.sum += s * s;
        self.n += 1;
        if self.n == BLOCK {
            self.close();
        }
    }

    fn close(&mut self) {
        if self.n > 0 {
            self.rms.push((self.sum / self.n as f64).sqrt() as f32);
        }
        self.sum = 0.0;
        self.n = 0;
    }

    /// The blocks, the last one however short it is.
    pub fn finish(mut self) -> Vec<f32> {
        self.close();
        self.rms
    }
}

/// The song's shape from the loudness of its blocks: `POINTS` steps, each the loudest block it
/// covers, in dB below the loudest step, `RANGE_DB` and quieter = 0, the loudest = 255. Empty
/// without blocks; all 0 for silence.
pub fn points(blocks: &[f32]) -> Vec<u8> {
    let n = blocks.len();
    if n == 0 {
        return vec![];
    }
    let loud: Vec<f32> = (0..POINTS)
        .map(|p| {
            let from = (p * n / POINTS).min(n - 1);
            let to = ((p + 1) * n / POINTS).max(from + 1).min(n);
            blocks[from..to].iter().cloned().fold(0.0, f32::max)
        })
        .collect();
    let top = loud.iter().cloned().fold(0.0, f32::max) as f64;
    loud.iter()
        .map(|&x| {
            if top <= 0.0 || x <= 0.0 {
                return 0;
            }
            let db = 20.0 * (x as f64 / top).log10();
            ((1.0 + db / RANGE_DB).clamp(0.0, 1.0) * 255.0).round() as u8
        })
        .collect()
}

/// Decode the song and measure its shape (`points()`), with FFmpeg below normal priority.
pub fn measure(path: &str) -> Result<Vec<u8>, String> {
    let mut child = crate::moods::low_priority_command(&decode_args(path))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg could not be started: {e}"))?;
    let mut out = child.stdout.take().ok_or("FFmpeg gave no output")?;
    let mut blocks = Blocks::default();
    let mut buf = vec![0u8; 64 * 1024];
    let mut carry: Vec<u8> = Vec::with_capacity(4);
    loop {
        let got = match out.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("The song could not be read: {e}"));
            }
        };
        let mut data = &buf[..got];
        // (a sample split between two reads)
        if !carry.is_empty() {
            let need = 4 - carry.len();
            let take = need.min(data.len());
            carry.extend_from_slice(&data[..take]);
            data = &data[take..];
            if carry.len() == 4 {
                blocks.push(f32::from_le_bytes([carry[0], carry[1], carry[2], carry[3]]));
                carry.clear();
            }
        }
        let whole = data.len() / 4 * 4;
        for c in data[..whole].chunks_exact(4) {
            blocks.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        }
        carry.extend_from_slice(&data[whole..]);
    }
    let mut err = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    let status = child.wait().map_err(|e| format!("FFmpeg could not be waited for: {e}"))?;
    if !status.success() {
        let msg = err.trim();
        let code = status.code().map(|c| format!("exit code {c}")).unwrap_or_else(|| "killed".into());
        return Err(format!("The song could not be decoded: {}", if msg.is_empty() { code } else { msg.to_string() }));
    }
    let shape = points(&blocks.finish());
    if shape.is_empty() {
        return Err("The song has no audio.".into());
    }
    Ok(shape)
}

const TABLE: &str = "CREATE TABLE IF NOT EXISTS waveforms (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, points BLOB)";

/// The songs' shapes measured before (table `waveforms` of library.sqlite).
pub struct WaveStore {
    db: rusqlite::Connection,
}

impl WaveStore {
    /// `path`: library.sqlite (None: `musiclib::default_path()`).
    pub fn open(path: Option<&Path>) -> rusqlite::Result<WaveStore> {
        let path = path.map(Path::to_path_buf).unwrap_or_else(crate::musiclib::default_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = rusqlite::Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(30))?;
        db.execute(TABLE, [])?;
        Ok(WaveStore { db })
    }

    /// The song's shape, when it was measured from the file as it is now.
    pub fn get(&self, path: &str) -> Option<Vec<u8>> {
        let (size, mtime) = crate::store::stat(path).ok()?;
        let (s, m, points): (i64, i64, Vec<u8>) = self
            .db
            .query_row("SELECT size, mtime_ns, points FROM waveforms WHERE path = ?", [path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .ok()?;
        (s == size && m == mtime && points.len() == POINTS).then_some(points)
    }

    pub fn put(&self, path: &str, points: &[u8]) {
        let Ok((size, mtime)) = crate::store::stat(path) else { return };
        let _ = self.db.execute("INSERT OR REPLACE INTO waveforms VALUES (?, ?, ?, ?)", rusqlite::params![path, size, mtime, points]);
    }
}

/// The song's shape: the one kept, else measured now and kept (`store` None: not kept).
pub fn shape_of(store: Option<&WaveStore>, path: &str) -> Result<Vec<u8>, String> {
    if let Some(p) = store.and_then(|s| s.get(path)) {
        return Ok(p);
    }
    let p = measure(path)?;
    if let Some(s) = store {
        s.put(path, &p);
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shape_follows_the_loudness_in_db() {
        assert!(points(&[]).is_empty());
        assert_eq!(points(&[0.0; 10]), vec![0; POINTS], "silence");
        // the first half at full level, the second 18 dB lower (half of RANGE_DB): 255 and about 128
        let quiet = 10f32.powf(-18.0 / 20.0);
        let mut blocks = vec![1.0f32; 480];
        blocks[240..].iter_mut().for_each(|b| *b = quiet);
        let p = points(&blocks);
        assert_eq!(p.len(), POINTS);
        assert!(p[..POINTS / 2].iter().all(|&v| v == 255), "{p:?}");
        assert!(p[POINTS / 2..].iter().all(|&v| (127..=128).contains(&v)), "{p:?}");
        // fewer blocks than steps: each step takes the block it lies in
        let p = points(&[1.0, 0.0]);
        assert!(p[..POINTS / 2].iter().all(|&v| v == 255) && p[POINTS / 2..].iter().all(|&v| v == 0), "{p:?}");
        // a step takes the loudest block it covers; far below the range = 0
        let mut blocks = vec![1e-4f32; POINTS * 4];
        blocks[9] = 1.0;
        let p = points(&blocks);
        assert_eq!(p[2], 255);
        assert_eq!(p[0], 0);
    }

    #[test]
    fn blocks_are_a_quarter_of_a_second_and_keep_the_last_part() {
        let mut b = Blocks::default();
        for i in 0..(BLOCK * 2 + 10) {
            b.push(if i < BLOCK { 0.5 } else { -0.25 });
        }
        b.push(f32::NAN);
        let rms = b.finish();
        assert_eq!(rms.len(), 3);
        assert!((rms[0] - 0.5).abs() < 1e-6 && (rms[1] - 0.25).abs() < 1e-6, "{rms:?}");
        assert!(rms[2] > 0.0 && rms[2] < 0.25, "the last short block, NaN as silence: {rms:?}");
    }

    #[test]
    fn the_decoding_arguments() {
        let a = decode_args("/m/a song.flac");
        let s = a.join(" ");
        assert!(s.starts_with("-v error -nostdin -threads 1 -i /m/a song.flac -map 0:a:0 -vn -ac 1 -ar 8000"), "{s}");
        assert!(s.ends_with("-f f32le -acodec pcm_f32le -"), "{s}");
    }
}
