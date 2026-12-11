//! The Android version's access to the music in the phone's storage (issue #13 item 9).
//!
//! The library reads songs by their paths and writes beside them (tags, lyrics files, Fix,
//! the trash), so the app asks for "All files access" (MANAGE_EXTERNAL_STORAGE, Android 11 and
//! newer): Android shows that switch only on a page of the system's settings, which `ask()` opens.
//! On Android 8 to 10 the storage permission of the app's own settings page does the same.
//! Everything goes through JNI, with the activity that `ndk_context` holds.

use jni::objects::JString;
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

/// The settings page with the app's "All files access" switch (Android 11 and newer), and the
/// app's own page of the system's settings (Android 8 to 10: its storage permission).
const ALL_FILES_PAGE: &str = "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION";
const APP_PAGE: &str = "android.settings.APPLICATION_DETAILS_SETTINGS";
const READ_STORAGE: &str = "android.permission.READ_EXTERNAL_STORAGE";

/// Runs `f` with the JNI environment and the activity (as an `android.content.Context`).
fn with_context<T>(
    f: impl FnOnce(&mut jni::Env, &AContext) -> Result<T, jni::errors::Error>,
) -> Result<T, String> {
    let ctx = ndk_context::android_context();
    if ctx.vm().is_null() || ctx.context().is_null() {
        return Err("no Android context".into());
    }
    // Safety: checked for null above; ndk_context holds a global reference to the activity
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm() as _) };
    vm.attach_current_thread(|env| -> Result<T, jni::errors::Error> {
        let context: jni::sys::jobject = ctx.context() as _;
        let context = unsafe { env.as_cast_raw::<Global<AContext>>(&context) }?;
        f(env, &context)
    })
    .map_err(|e| e.to_string())
}

/// The Android version the phone runs (its API level).
pub fn sdk() -> i32 {
    with_context(|env, _| AVersion::SDK_INT(env)).unwrap_or(0)
}

/// True when the app may read and change the music in the shared storage.
pub fn has_access() -> bool {
    let result = with_context(|env, context| {
        if AVersion::SDK_INT(env)? >= 30 {
            AEnvironment::is_external_storage_manager(env)
        } else {
            let permission = JString::new(env, READ_STORAGE)?;
            Ok(context.check_self_permission(env, &permission)? == 0)
        }
    });
    match result {
        Ok(v) => v,
        Err(e) => {
            realhires::applog::warning("android", &format!("Could not ask Android whether the app may read the music: {e}"));
            false
        }
    }
}

/// Opens the system's settings page where the user lets the app reach the music.
pub fn ask() {
    let result = with_context(|env, context| {
        let page = if AVersion::SDK_INT(env)? >= 30 { ALL_FILES_PAGE } else { APP_PAGE };
        let package = context.get_package_name(env)?;
        let package = package.try_to_string(env)?;
        let action = JString::new(env, page)?;
        let uri = JString::new(env, format!("package:{package}"))?;
        let uri = AUri::parse(env, uri)?;
        let intent = AIntent::new_with_uri(env, &action, &uri)?;
        context.start_activity(env, &intent)
    });
    if let Err(e) = result {
        realhires::applog::warning("android", &format!("Could not open Android's settings for the access to the music: {e}"));
    }
}
