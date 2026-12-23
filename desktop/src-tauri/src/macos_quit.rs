//! Route AppKit's actual `terminate:` entry point to Tauri's safe shutdown.
//! The old hook added an optional delegate method after Tao's setDelegate and
//! returned TerminateCancel. Merely adding that method does not establish that
//! AppKit will dispatch to it (delegate capability caching is opaque).
//! TaoApp inherits terminate: from NSApplication, so override it on TaoApp only,
//! leaving the delegate and its launch/reopen callbacks untouched.

use std::sync::OnceLock;

use objc2::runtime::{AnyObject, Imp, Sel};
use objc2_app_kit::NSApplication;
use tauri::AppHandle;

static QUIT_HANDLE: OnceLock<AppHandle> = OnceLock::new();

extern "C-unwind" fn request_safe_quit(
    _application: &AnyObject,
    _selector: Sel,
    _sender: *mut AnyObject,
) {
    if let Some(handle) = QUIT_HANDLE.get() {
        tracing::info!("AppKit terminate: -> Tauri safe Quit");
        // request_exit queues ExitRequested; that handler unloads Metal engines
        // before the runtime exits. Do not call NSApplication's native teardown.
        handle.exit(0);
    }
}

pub fn install(handle: AppHandle) -> Result<(), &'static str> {
    let marker = objc2::MainThreadMarker::new().ok_or("Quit handler needs main thread")?;
    let application = NSApplication::sharedApplication(marker);
    let class = application.class();
    if class.name().to_bytes() != b"TaoApp" {
        return Err("unexpected NSApplication class; refusing global override");
    }
    QUIT_HANDLE
        .set(handle)
        .map_err(|_| "Quit handler already set")?;
    let selector = objc2::sel!(terminate:);
    let implementation: Imp = unsafe { std::mem::transmute(request_safe_quit as *const ()) };
    // Add an override for the inherited method; fail closed if Tao owns one in
    // a future release. No replacement of another implementation or delegate.
    let added = unsafe {
        objc2::ffi::class_addMethod(
            class as *const _ as *mut _,
            selector,
            implementation,
            c"v@:@".as_ptr(),
        )
    };
    if !added.as_bool() {
        return Err("cannot install TaoApp terminate: override");
    }
    tracing::info!("standard Quit installed on TaoApp terminate:");
    Ok(())
}
