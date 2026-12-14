//! Updates inside the phone app (APK 1.1; the user's ask of 2026-12-13, "Updates"): after
//! updatewin.rs has downloaded the new version's `.apk` and checked its size and SHA-256 against
//! what GitHub lists, `start()` hands it to Android's package installer
//! (packaging/android/java/…/Installer.java, a `PackageInstaller` session).  Android asks the
//! user to confirm, installs it over this copy (the same package and signing key, so the
//! library, settings and everything else stay) and closes the app; `state()` says what Android
//! answered meanwhile when it did not install it.  The first time, Android wants the user to let
//! this app install apps: `start()` then opens Android's page for that and says so.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

/// What handing the `.apk` to Android did.
#[derive(Debug, PartialEq)]
pub enum Started {
    /// Android has it and asks the user to confirm
    Asked,
    /// the user must first allow this app to install apps (Android's page for that is open)
    Allow,
    Failed(String),
}

/// What Android said about the update since (Installer.state).
#[derive(Debug, PartialEq)]
pub enum State {
    /// nothing asked, or Android has not answered yet
    Waiting,
    Cancelled,
    Failed(String),
}

/// Installer.start()'s answer.
pub fn parse_started(answer: &str) -> Started {
    match answer.split_once('\t') {
        _ if answer.is_empty() => Started::Asked,
        _ if answer == "allow" => Started::Allow,
        Some((_, why)) if !why.trim().is_empty() => Started::Failed(why.trim().to_string()),
        _ => Started::Failed(answer.trim().to_string()),
    }
}

/// Installer.state.
pub fn parse_state(text: &str) -> State {
    let (word, why) = text.split_once('\t').unwrap_or((text, ""));
    match word {
        "cancelled" => State::Cancelled,
        "failed" => State::Failed(why.trim().to_string()),
        _ => State::Waiting,
    }
}

#[cfg(target_os = "android")]
pub use android::{start, state};

#[cfg(target_os = "android")]
mod android {
    use jni::objects::{JString, JValue};
    use jni::{jni_sig, jni_str};

    use crate::android::with_activity;

    fn text_of(env: &mut jni::Env, value: jni::objects::JObject<'_>) -> Result<String, jni::errors::Error> {
        let text = env.cast_local::<JString>(value)?;
        if text.is_null() {
            return Ok(String::new());
        }
        text.try_to_string(env)
    }

    /// Hand the downloaded `.apk` to Android's installer (from the app's own thread).
    pub fn start(path: &std::path::Path) -> super::Started {
        let path = path.to_string_lossy().into_owned();
        let answer = with_activity(|env, activity| {
            let path = JString::new(env, path.as_str())?;
            let value = env
                .call_method(activity, jni_str!("installUpdate"), jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"), &[JValue::Object(&path)])?
                .l()?;
            text_of(env, value)
        });
        match answer {
            Ok(a) => super::parse_started(&a),
            Err(e) => super::Started::Failed(e),
        }
    }

    /// What Android said since (asked every frame while the app waits).
    pub fn state() -> super::State {
        let text = with_activity(|env, activity| {
            let value = env.call_method(activity, jni_str!("installState"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
            text_of(env, value)
        });
        super::parse_state(&text.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn androids_answers_about_the_update_are_read() {
        assert_eq!(parse_started(""), Started::Asked);
        assert_eq!(parse_started("allow"), Started::Allow);
        assert_eq!(parse_started("failed\tjava.io.IOException: no space"), Started::Failed("java.io.IOException: no space".into()));
        assert_eq!(parse_state(""), State::Waiting);
        assert_eq!(parse_state("busy"), State::Waiting);
        assert_eq!(parse_state("cancelled\t"), State::Cancelled);
        assert_eq!(parse_state("failed\tINSTALL_FAILED_UPDATE_INCOMPATIBLE"), State::Failed("INSTALL_FAILED_UPDATE_INCOMPATIBLE".into()));
    }
}
