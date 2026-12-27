//! 2.50.4 (the user's report: a song Quality Check calls "Fake lossless" was shown as "Hi-Res
//! Lossless"): what the quality badges know about songs that have been checked.
//!
//! `musiclib::quality()` names a song's format as its file has it.  For a song whose saved
//! result says fake lossless or fake hi-res, `player::quality_label()` and
//! `look::Palette::quality_of()` show that verdict instead: the player bar, Playback info, the
//! Quality column and the album pages.  A song that has not been checked keeps its format's name.
//!
//! The verdicts are of a file as it was judged (its size and modification time), so a song that
//! was fixed or replaced since is not called fake.  The saved ones are read in the background
//! (`App::load_fakes()`); those of a scan, a look-up or a fix are noted as they come.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use realhires::musiclib::Track;
use realhires::store::FakeFile;
use realhires::verdict::Verdict;

/// A file as it was judged: its size, its modification time, and the verdict if it is fake.
type Judged = (i64, i64, Option<Verdict>);

thread_local! {
    static KNOWN: RefCell<HashMap<String, Vec<Judged>>> = RefCell::default();
    /// the saved results are being read
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

fn fake(v: Verdict) -> Option<Verdict> {
    matches!(v, Verdict::FakeLossless | Verdict::Fake).then_some(v)
}

/// The verdict to show for this song in place of its format's name: fake lossless or fake hi-res.
pub fn fake_of(t: &Track) -> Option<Verdict> {
    KNOWN.with_borrow(|known| {
        let judged = known.get(&t.path)?;
        match judged.iter().find(|j| (j.0, j.1) == (t.size, t.mtime_ns)) {
            Some(j) => j.2,
            // the file has just changed (lyrics were written into it, say) and its saved result is
            // being read again: what was last known, rather than "Hi-Res Lossless" for a moment
            None if LOADING.get() => judged.last()?.2,
            None => None,
        }
    })
}

/// The verdict of a file as it is now (`stamp`: its size and modification time).
pub fn note(path: &str, stamp: (i64, i64), verdict: Verdict) {
    KNOWN.with_borrow_mut(|known| {
        let judged = known.entry(path.to_string()).or_default();
        judged.retain(|j| (j.0, j.1) != stamp);
        judged.push((stamp.0, stamp.1, fake(verdict)));
    });
}

/// The saved results are read again (`loaded()` brings them).
pub fn loading() {
    LOADING.set(true);
}

/// The fakes among the saved results; what was noted for the same file since they were read stays.
pub fn loaded(fakes: Vec<FakeFile>) {
    LOADING.set(false);
    KNOWN.with_borrow_mut(|known| {
        for f in fakes {
            let judged = known.entry(f.path).or_default();
            if !judged.iter().any(|j| (j.0, j.1) == (f.size, f.mtime_ns)) {
                judged.push((f.size, f.mtime_ns, fake(f.verdict)));
            }
        }
    });
}

/// The app renamed a file: what is known about it goes with it, behind what the new name has
/// been judged as already (2.61: Fix checks the .m4a it made of a .flac before this is told).
pub fn renamed(old: &str, new: &str) {
    KNOWN.with_borrow_mut(|known| {
        if let Some(mut judged) = known.remove(old) {
            let newer = known.remove(new).unwrap_or_default();
            judged.retain(|j| !newer.iter().any(|n| (n.0, n.1) == (j.0, j.1)));
            judged.extend(newer);
            known.insert(new.to_string(), judged);
        }
    });
}

/// Files were deleted.
pub fn forget(gone: &HashSet<&str>) {
    KNOWN.with_borrow_mut(|known| known.retain(|p, _| !gone.contains(p.as_str())));
}

/// Nothing is known any more (the saved results were deleted, or other detection settings chosen).
pub fn clear() {
    LOADING.set(false);
    KNOWN.with_borrow_mut(HashMap::clear);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(size: i64, mtime_ns: i64) -> Track {
        Track { path: "/m/a.flac".into(), size, mtime_ns, ..Default::default() }
    }

    #[test]
    fn a_verdict_belongs_to_the_file_it_was_made_for() {
        clear();
        let saved = |size, verdict| FakeFile { path: "/m/a.flac".into(), size, mtime_ns: 5, verdict };
        assert_eq!(fake_of(&track(10, 5)), None);
        loaded(vec![saved(10, Verdict::FakeLossless)]);
        assert_eq!(fake_of(&track(10, 5)), Some(Verdict::FakeLossless));
        assert_eq!(fake_of(&track(11, 6)), None, "another file since: not called fake");
        // while its result is read again, the last one known is shown
        loading();
        assert_eq!(fake_of(&track(11, 6)), Some(Verdict::FakeLossless));
        loaded(vec![]);
        assert_eq!(fake_of(&track(11, 6)), None);
        // fixed: the new file is genuine, the library still knows the old one
        note("/m/a.flac", (7, 9), Verdict::NotHires);
        assert_eq!(fake_of(&track(10, 5)), Some(Verdict::FakeLossless));
        assert_eq!(fake_of(&track(7, 9)), None);
        // judged again in this session: older saved results do not take its place
        note("/m/a.flac", (10, 5), Verdict::Real);
        loaded(vec![saved(10, Verdict::Fake)]);
        assert_eq!(fake_of(&track(10, 5)), None);
        note("/m/a.flac", (10, 5), Verdict::Fake);
        renamed("/m/a.flac", "/m/b.flac");
        assert_eq!(fake_of(&track(10, 5)), None);
        assert_eq!(fake_of(&Track { path: "/m/b.flac".into(), ..track(10, 5) }), Some(Verdict::Fake));
        // turned back into AAC: the new file has been judged before the app hears of its name
        note("/m/b.m4a", (3, 4), Verdict::Lossy);
        renamed("/m/b.flac", "/m/b.m4a");
        loading();
        assert_eq!(fake_of(&Track { path: "/m/b.m4a".into(), ..track(3, 4) }), None);
        clear();
        assert_eq!(fake_of(&Track { path: "/m/b.flac".into(), ..track(10, 5) }), None);
    }
}
