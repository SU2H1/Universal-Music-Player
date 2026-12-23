//! What `rust/tools/train_moods.py` learns from: for every song of standard input (an id, a
//! path and its length in seconds, separated by tabs) a line with the id, today's mood, the
//! average of what the network hears and `moodnet::measured()`.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

use realhires::moods;

fn main() {
    let songs: Vec<String> = std::io::stdin().lock().lines().map_while(Result::ok).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| {
                while let Some(line) = songs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let f: Vec<&str> = line.split('\t').collect();
                    match moods::hear_file(f[1], f[2].parse().unwrap_or(0.0)) {
                        Ok((m, heard)) if !heard.is_empty() => {
                            let numbers: Vec<String> = heard.iter().map(f64::to_string).collect();
                            let _ = writeln!(std::io::stdout().lock(), "{}\t{}\t{}", f[0], m.mood, numbers.join("\t"));
                        }
                        Ok(_) => eprintln!("{}: nothing to hear", f[1]),
                        Err(e) => eprintln!("{}: {e}", f[1]),
                    }
                }
            });
        }
    });
}
