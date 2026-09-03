use std::ffi::{CStr, CString};
use std::path::PathBuf;

/// Returns a writable, application-specific data directory created by SDL.
///
/// This is available after [`crate::Engine`] initialization. On Android it is
/// private internal storage; desktop platforms use their conventional per-user
/// application data location.
pub fn application_data_path(organization: &str, application: &str) -> Result<PathBuf, String> {
    let organization = CString::new(organization)
        .map_err(|_| "application organization contains a null byte".to_string())?;
    let application = CString::new(application)
        .map_err(|_| "application name contains a null byte".to_string())?;
    let raw = unsafe {
        sdl3_sys::filesystem::SDL_GetPrefPath(organization.as_ptr(), application.as_ptr())
    };
    if raw.is_null() {
        return Err(format!(
            "SDL could not resolve the application data path: {}",
            sdl_error()
        ));
    }
    let path = unsafe { CStr::from_ptr(raw) }
        .to_string_lossy()
        .into_owned();
    unsafe { sdl3_sys::stdinc::SDL_free(raw.cast()) };
    Ok(PathBuf::from(path))
}

/// Returns Android's writable, app-specific external-storage directory.
///
/// Files here remain device-local but can be inspected through Android's file
/// tooling without requesting broad access to the user's media collection.
#[cfg(target_os = "android")]
pub fn android_external_storage_path() -> Result<PathBuf, String> {
    let state = unsafe { sdl3_sys::system::SDL_GetAndroidExternalStorageState() };
    if state & sdl3_sys::system::SDL_ANDROID_EXTERNAL_STORAGE_WRITE == 0 {
        return Err("Android external storage is not currently writable".to_string());
    }
    let raw = unsafe { sdl3_sys::system::SDL_GetAndroidExternalStoragePath() };
    if raw.is_null() {
        return Err(format!(
            "SDL could not resolve Android external storage: {}",
            sdl_error()
        ));
    }
    Ok(PathBuf::from(
        unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned(),
    ))
}

fn sdl_error() -> String {
    let raw = sdl3_sys::error::SDL_GetError();
    if raw.is_null() {
        "unknown SDL error".to_string()
    } else {
        unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(target_os = "android")]
static ANDROID_ACTIVITY: std::sync::OnceLock<jni::objects::GlobalRef> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub(crate) fn initialize_android_context() -> Result<(), String> {
    if ANDROID_ACTIVITY.get().is_some() {
        return Ok(());
    }

    let raw_environment = unsafe { sdl3_sys::system::SDL_GetAndroidJNIEnv() };
    if raw_environment.is_null() {
        return Err(format!(
            "SDL did not provide the Android JNI environment: {}",
            sdl_error()
        ));
    }
    let raw_activity = unsafe { sdl3_sys::system::SDL_GetAndroidActivity() };
    if raw_activity.is_null() {
        return Err(format!(
            "SDL did not provide the Android activity: {}",
            sdl_error()
        ));
    }

    let environment = unsafe { jni::JNIEnv::from_raw(raw_environment.cast()) }
        .map_err(|error| format!("invalid Android JNI environment: {error}"))?;
    let local_activity = unsafe { jni::objects::JObject::from_raw(raw_activity.cast()) };
    let activity = environment
        .new_global_ref(&local_activity)
        .map_err(|error| format!("failed to retain the Android activity: {error}"))?;
    let java_vm = environment
        .get_java_vm()
        .map_err(|error| format!("failed to resolve the Android Java VM: {error}"))?;
    environment
        .delete_local_ref(local_activity)
        .map_err(|error| format!("failed to release the Android activity reference: {error}"))?;

    let activity_pointer = activity.as_obj().as_raw().cast();
    unsafe {
        ndk_context::initialize_android_context(
            java_vm.get_java_vm_pointer().cast(),
            activity_pointer,
        )
    };
    ANDROID_ACTIVITY
        .set(activity)
        .map_err(|_| "Android activity context was initialized concurrently".to_string())
}
