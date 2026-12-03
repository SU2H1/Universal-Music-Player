//! The command-line tool on the synthetic library, with every export.  This
//! replaced the Python version's `test_cli_scan_with_exports` (2026-12-03).

#[path = "../../core/tests/common/synth.rs"]
mod synth;

use std::process::Command;

#[test]
fn cli_scan_with_exports() {
    let (dir, _) = synth::library();
    let tmp = std::env::temp_dir().join(format!("realhires-cli-exports-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let (json, csv, plots) = (tmp.join("r.json"), tmp.join("r.csv"), tmp.join("plots"));
    let out = Command::new(env!("CARGO_BIN_EXE_realhires"))
        .arg(dir)
        .args(["-j", "2", "--no-color", "--json"])
        .arg(&json)
        .arg("--csv")
        .arg(&csv)
        .arg("--plot")
        .arg(&plots)
        // never the user's saved results or settings
        .env("REALHIRES_RESULTS", tmp.join("results.sqlite"))
        .env("REALHIRES_SETTINGS", tmp.join("settings.json"))
        .output()
        .expect("run the CLI");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains("FAKE HI-RES") && stdout.contains("REAL HI-RES"), "{stdout}");
    assert!(stdout.contains('%'), "the percentage summary: {stdout}");
    let data = std::fs::read_to_string(&json).unwrap();
    for verdict in ["\"FAKE HI-RES\"", "\"REAL HI-RES\"", "\"NOT HI-RES\"", "\"summary\"", "\"flags\""] {
        assert!(data.contains(verdict), "{verdict} missing from the JSON");
    }
    assert!(std::fs::read_to_string(&csv).unwrap().starts_with("path,verdict"));
    let svgs = std::fs::read_dir(&plots).unwrap().filter(|e| {
        e.as_ref().unwrap().path().extension().map_or(false, |x| x == "svg")
    }).count();
    assert!(svgs >= 10, "{svgs} plots");
    let _ = std::fs::remove_dir_all(&tmp);
}
