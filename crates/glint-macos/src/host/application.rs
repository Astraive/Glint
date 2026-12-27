//! The main thread: AppKit's, for as long as the core runs.

use std::panic;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSEvent, NSEventModifierFlags, NSEventType,
};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint};
use signal_hook::consts::SIGTERM;

/// AppKit serves the main thread's queue now.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// AppKit waits for the core to end, and ends the process then.
static QUITTING: AtomicBool = AtomicBool::new(false);

define_class!(
    // SAFETY: NSObject has no subclassing requirements and Delegate has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        /// Logging out, restarting or somebody else asks Glint to quit. AppKit
        /// would end the process at once, so the core is asked as every other
        /// ending asks it, with SIGTERM, and AppKit waits.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _application: &NSApplication) -> NSApplicationTerminateReply {
            if QUITTING.swap(true, Ordering::SeqCst)
                || signal_hook::low_level::raise(SIGTERM).is_ok()
            {
                NSApplicationTerminateReply::TerminateLater
            } else {
                NSApplicationTerminateReply::TerminateNow
            }
        }
    }
);

impl Delegate {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(());
        // SAFETY: NSObject's init takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

/// Whether AppKit has the main thread and does what other threads send there.
pub(crate) fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// Runs `core` and returns what it returns. On the main thread of a process in
/// a login session `core` gets a thread of its own, and AppKit has the main one
/// until `core` ends. Anywhere else, over SSH for example, `core` simply runs
/// and no surface can be shown.
///
/// # Panics
///
/// When `core` panics, with the same payload.
pub fn with_application<T: Send + 'static>(core: impl FnOnce() -> T + Send + 'static) -> T {
    let Some(main_thread) = MainThreadMarker::new() else {
        return core();
    };
    // Without a window server, AppKit ends the process.
    if CGSessionCopyCurrentDictionary().is_none() {
        return core();
    }
    let application = NSApplication::sharedApplication(main_thread);
    // No Dock icon and no menu bar of its own.
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // The application keeps only a weak reference.
    let delegate = Delegate::new(main_thread);
    application.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    RUNNING.store(true, Ordering::SeqCst);
    let core = thread::Builder::new()
        .name("glint-core".to_owned())
        .spawn(move || {
            let _stop = Stop;
            core()
        })
        .expect("the system can start a thread");
    application.run();
    RUNNING.store(false, Ordering::SeqCst);
    core.join()
        .unwrap_or_else(|panicked| panic::resume_unwind(panicked))
}

/// Ends AppKit's loop when the core ends, however it does.
struct Stop;

impl Drop for Stop {
    fn drop(&mut self) {
        DispatchQueue::main().exec_async(|| {
            let main_thread = MainThreadMarker::new().expect("the main queue's thread");
            let application = NSApplication::sharedApplication(main_thread);
            if QUITTING.load(Ordering::SeqCst) {
                application.replyToApplicationShouldTerminate(true);
                return;
            }
            application.stop(None);
            // The loop looks at that after the next event only.
            let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                NSEventType::ApplicationDefined,
                NSPoint::new(0.0, 0.0),
                NSEventModifierFlags::empty(),
                0.0,
                0,
                None,
                0,
                0,
                0,
            );
            if let Some(event) = event {
                application.postEvent_atStart(&event, true);
            }
        });
    }
}
