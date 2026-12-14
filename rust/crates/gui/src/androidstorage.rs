//! The Android version's access to the music in the phone's storage (issue #13 item 9).
//!
//! The library reads songs by their paths and writes beside them (tags, lyrics files, Fix,
//! the trash), so the app asks for "All files access" (MANAGE_EXTERNAL_STORAGE, Android 11 and
//! newer): Android shows that switch only on a page of the system's settings, which `ask()` opens.
//! On Android 8 to 10 the storage permission does the same, asked for with Android's own dialog
//! (and, once that was answered, on the app's page of the system's settings).
//! Reading alone also works with "Music and audio" (READ_MEDIA_AUDIO, Android 13 and newer) or the
//! older storage permission, which a user may have given on the app's page: `access()` tells the
//! two apart, so the songs play while only saving beside them waits for the switch.
//! Everything goes through JNI, with the activity that `ndk_context` holds; every failure is
//! returned (and logged) with Java's exception, so the card can say what went wrong.

use std::sync::atomic::{AtomicBool, Ordering};

use jni::objects::{JObjectArray, JString};
use jni::refs::Global;

jni::bind_java_type! {
    AUri => "android.net.Uri",
    methods {
        static fn parse(uri: JString) -> AUri
    }
}

jni::bind_java_type! {
    AIntent => "android.content.Intent",
    type_map {
        AUri => "android.net.Uri"
    },
    constructors {
        fn new_with_action(action: JString),
        fn new_with_uri(action: JString, uri: AUri)
    }
}

jni::bind_java_type! {
    AContext => "android.content.Context",
    type_map {
        AIntent => "android.content.Intent"
    },
    methods {
        fn start_activity(intent: AIntent),
        fn get_package_name() -> JString,
        fn check_self_permission(permission: JString) -> jint
    }
}

jni::bind_java_type! {
    AActivity => "android.app.Activity",
    type_map {
        AContext => "android.content.Context"
    },
    is_instance_of {
        context: AContext
    },
    methods {
        fn request_permissions(permissions: JString[], request_code: jint)
    }
}

jni::bind_java_type! {
    AEnvironment => "android.os.Environment",
    methods {
        static fn is_external_storage_manager() -> bool
    }
}

jni::bind_java_type! {
    AVersion => "android.os.Build$VERSION",
    fields {
        #[allow(non_snake_case)]
        static SDK_INT: jint
    }
}

/// The settings page with the app's own "All files access" switch (Android 11 and newer), the
/// list of every app's switch (some phones have only that one), and the app's page of the
/// system's settings (its permissions).
const ALL_FILES_PAGE: &str = "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION";
const ALL_FILES_LIST: &str = "android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION";
const APP_PAGE: &str = "android.settings.APPLICATION_DETAILS_SETTINGS";
const READ_STORAGE: &str = "android.permission.READ_EXTERNAL_STORAGE";
const WRITE_STORAGE: &str = "android.permission.WRITE_EXTERNAL_STORAGE";
const READ_AUDIO: &str = "android.permission.READ_MEDIA_AUDIO";

/// Android 8 to 10: the permission dialog was shown once in this run (Android shows it no more
/// once it was refused for good, so the next tap opens the app's page instead).
static DIALOG_SHOWN: AtomicBool = AtomicBool::new(false);
/// A failed check is logged once, not every 2 seconds.
static CHECK_LOGGED: AtomicBool = AtomicBool::new(false);

/// What the app may do with the music in the shared storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// read the songs (play them, read their tags)
    pub read: bool,
    /// change them and write beside them (tags, lyrics files, Fix, the trash)
    pub write: bool,
}

/// Runs `f` with the JNI environment and the activity (as an `android.content.Context`).
fn with_context<T>(
    f: impl FnOnce(&mut jni::Env, &AContext) -> Result<T, jni::errors::Error>,
) -> Result<T, String> {
    let ctx = ndk_context::android_context();
    // the activity, so that the settings pages open from it (the Application that ndk_context
    // holds may start an activity only with FLAG_ACTIVITY_NEW_TASK: the user's report on 1.0 of
    // 2026-12-14, "Allow Access…" did nothing) and the permission dialog can be asked for
    let context = crate::android::activity_ptr().unwrap_or(ctx.context());
    if ctx.vm().is_null() || context.is_null() {
        return Err("no Android context".into());
    }
    // Safety: checked for null above; AndroidApp (or ndk_context) holds a global reference to it
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm() as _) };
    vm.attach_current_thread(|env| -> Result<T, jni::errors::Error> {
        let context: jni::sys::jobject = context as _;
        let context = unsafe { env.as_cast_raw::<Global<AContext>>(&context) }?;
        f(env, &context)
    })
    .map_err(|e| e.to_string())
}

/// The Android version the phone runs (its API level).
pub fn sdk() -> i32 {
    with_context(|env, _| AVersion::SDK_INT(env)).unwrap_or(0)
}

fn granted(env: &mut jni::Env, context: &AContext, permission: &str) -> Result<bool, jni::errors::Error> {
    let permission = JString::new(env, permission)?;
    // PackageManager.PERMISSION_GRANTED
    Ok(context.check_self_permission(env, &permission)? == 0)
}

/// What the app may do with the music now (an error when Android could not be asked).
pub fn access() -> Result<Access, String> {
    let result = with_context(|env, context| {
        let sdk = AVersion::SDK_INT(env)?;
        let manager = sdk >= 30 && AEnvironment::is_external_storage_manager(env)?;
        let read = manager || granted(env, context, if sdk >= 33 { READ_AUDIO } else { READ_STORAGE })?;
        let write = if sdk >= 30 { manager } else { read && granted(env, context, WRITE_STORAGE)? };
        Ok(Access { read, write })
    });
    if let Err(e) = &result {
        if !CHECK_LOGGED.swap(true, Ordering::Relaxed) {
            realhires::applog::warning("android", &format!("Could not ask Android whether the app may reach the music: {e}"));
        }
    }
    result
}

/// Opens a page of the system's settings: `action`, for this app when `for_app`.
fn open_page(action: &str, for_app: bool) -> Result<(), String> {
    with_context(|env, context| {
        let action = JString::new(env, action)?;
        let intent = if for_app {
            let package = context.get_package_name(env)?;
            let package = package.try_to_string(env)?;
            let uri = JString::new(env, format!("package:{package}"))?;
            let uri = AUri::parse(env, uri)?;
            AIntent::new_with_uri(env, &action, &uri)?
        } else {
            AIntent::new_with_action(env, &action)?
        };
        context.start_activity(env, &intent)
    })
}

/// Shows Android's dialog that asks for the storage permission (Android 8 to 10).
fn permission_dialog() -> Result<(), String> {
    with_context(|env, context| {
        let activity = env.as_cast::<AActivity>(context)?;
        let first = JString::new(env, READ_STORAGE)?;
        let permissions = JObjectArray::<JString>::new(env, 2, &first)?;
        let second = JString::new(env, WRITE_STORAGE)?;
        permissions.set_element(env, 1, &second)?;
        // NativeActivity ignores the answer: the card asks `access()` again every 2 seconds
        activity.request_permissions(env, &permissions, 9)
    })
}

/// Asks Android for the access: the system's "All files access" switch (Android 11 and newer:
/// the app's own page, else the list of apps, else the app's page of settings), or the
/// permission dialog (Android 8 to 10; the app's page once the dialog was shown). Returns what
/// went wrong when nothing could be opened.
pub fn ask() -> Result<(), String> {
    let mut tries: Vec<(&str, Box<dyn Fn() -> Result<(), String>>)> = Vec::new();
    if sdk() >= 30 {
        tries.push(("All files access", Box::new(|| open_page(ALL_FILES_PAGE, true))));
        tries.push(("All files access list", Box::new(|| open_page(ALL_FILES_LIST, false))));
    } else if !DIALOG_SHOWN.swap(true, Ordering::Relaxed) {
        tries.push(("permission dialog", Box::new(permission_dialog)));
    }
    tries.push(("app settings", Box::new(|| open_page(APP_PAGE, true))));
    let mut failed = Vec::new();
    for (what, open) in &tries {
        match open() {
            Ok(()) => {
                if !failed.is_empty() {
                    realhires::applog::warning("android", &format!("Opened {what} after: {}", failed.join("; ")));
                }
                return Ok(());
            }
            Err(e) => failed.push(format!("{what}: {e}")),
        }
    }
    let all = failed.join("; ");
    realhires::applog::warning("android", &format!("Could not open Android's settings for the access to the music: {all}"));
    Err(all)
}
