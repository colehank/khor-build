//! Resolve storage from the actual Activity before any node or command starts.
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tauri::tao::platform::android::prelude::{
    jni::{
        self,
        objects::{JObject, JString},
        JavaVM,
    },
    main_android_context,
};

pub(super) fn initialize() -> Result<(), String> {
    // Tao starts Rust on its own thread before Java finishes registering the
    // Activity. Waiting here lets that Java thread finish onActivityCreate.
    let until = Instant::now() + Duration::from_secs(5);
    let activity = loop {
        if let Some(activity) = main_android_context() {
            break activity;
        }
        if Instant::now() >= until {
            return Err("Android Activity was not ready to select app storage".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let root = (|| -> jni::errors::Result<PathBuf> {
        // Tao keeps this JVM and Activity global reference alive for the
        // running app. Borrow them only to obtain Context.getFilesDir().
        let vm = unsafe { JavaVM::from_raw(activity.java_vm.cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let context = unsafe { JObject::from_raw(activity.context_jobject.cast()) };
        let directory = env
            .call_method(&context, "getFilesDir", "()Ljava/io/File;", &[])?
            .l()?;
        let path: JString = env
            .call_method(&directory, "getAbsolutePath", "()Ljava/lang/String;", &[])?
            .l()?
            .into();
        let path: String = env.get_string(&path)?.into();
        Ok(PathBuf::from(path))
    })()
    .map_err(|error| format!("Android app storage: {error}"))?;
    khor_node::Node::set_android_data_root(root)
}
