//! The user asked for the lyrics code to be credited (2026-11-24): LRCLIB and
//! LRCGET (both MIT, by tranxuanthang) are named in the README, the packaged
//! README and both places of the app (lyrics window, About).  Since 2.24.0 the
//! release notes carry no credits: the README's Acknowledgements is the one place
//! (the user's rule of 2026-12-10).
//! This replaced `test_lrclib_and_lrcget_are_credited` of the Python tests when
//! development moved to Rust only (2026-12-03).

use std::path::{Path, PathBuf};

use realhires::lyrics::{ABOUT_CREDIT, CREDIT};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(root().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn lrclib_and_lrcget_are_credited() {
    for name in ["README.md", "packaging/README-RELEASE.txt"] {
        let text = read(name);
        for needed in ["lrclib.net", "github.com/tranxuanthang/lrcget", "Copyright (c) 2023 tranxuanthang",
            "Copyright (c) 2024 tranxuanthang", "MIT License"] {
            assert!(text.contains(needed), "{name} lacks {needed:?}");
        }
    }
    let notes = read("packaging/RELEASE_NOTES.md");
    assert!(!notes.contains("## Credits"), "the credits are in the README's Acknowledgements, not on every release page");
    assert!(read("README.md").contains("## Acknowledgements"));
    assert!(CREDIT.contains("LRCLIB") && CREDIT.contains("LRCGET by tranxuanthang"), "{CREDIT}");
    assert!(ABOUT_CREDIT.contains("LRCGET by tranxuanthang (MIT License)"), "{ABOUT_CREDIT}");
    assert!(read("rust/crates/gui/src/lyrics.rs").contains("CREDIT.into()"));
    assert!(read("rust/crates/gui/src/app.rs").contains("ABOUT_CREDIT"));
}
