//! What `Main.java` calls: `start(context, code)` once per test, and `log()` for the page.

use std::ffi::c_void;
use std::sync::{Mutex, Once};

use jni::objects::{JClass, JObject, JString};
use jni::EnvUnowned;

use crate::Log;

static LOG: Mutex<Option<Log>> = Mutex::new(None);
static CONTEXT: Once = Once::new();

#[no_mangle]
pub extern "system" fn Java_io_github_su2h1_linktest_Main_start<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, context: JObject<'local>, code: JString<'local>) {
    env.with_env(|env| -> jni::errors::Result<()> {
        // iroh asks Android for the network's DNS servers through the app's context
        let (vm, context) = (env.get_java_vm()?, env.new_global_ref(&context)?);
        CONTEXT.call_once(|| unsafe {
            ndk_context::initialize_android_context(vm.get_raw() as *mut c_void, context.as_raw() as *mut c_void);
            std::mem::forget(context);
        });
        let code = code.try_to_string(env)?;
        let log = Log::new(false);
        *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(log.clone());
        std::thread::spawn(move || {
            let result = tokio::runtime::Runtime::new().map_err(crate::Error::from).and_then(|rt| rt.block_on(crate::test(&code, log.clone())));
            if let Err(e) = result {
                log.line(format!("FAILED: {e}"));
                log.line("DONE. Please send a screenshot of this page.");
            }
        });
        Ok(())
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}

#[no_mangle]
pub extern "system" fn Java_io_github_su2h1_linktest_Main_log<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>) -> JString<'local> {
    env.with_env(|env| -> jni::errors::Result<JString<'local>> {
        let text = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(Log::text).unwrap_or_default();
        JString::new(env, text)
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}
