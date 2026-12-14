//! The add-on check's process on Android (APK 1.1): `addonwin::probe_command()` runs this
//! program with `--addon-probe ADDON ANSWER.json`, as the desktop runs the app itself, because
//! Android starts no second copy of an app. `packaging/android/build_apk.sh` puts it into the
//! APK as `lib/arm64-v8a/libaddonprobe.so`, the only folder an app may run programs from.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args = match args.first().map(String::as_str) {
        Some(realhires::addons::PROBE_ARG) => &args[1..],
        _ => &args[..],
    };
    std::process::exit(realhires::addons::probe_main(args));
}
