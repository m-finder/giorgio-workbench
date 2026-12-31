use block2::RcBlock;
use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use objc2::encode::{Encode, Encoding};
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{class, ffi, msg_send, sel, AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSCursor, NSImage, NSModalResponseCancel, NSModalResponseOK, NSOpenPanel, NSView,
};
use objc2_foundation::{NSData, NSPoint, NSString, NSURL};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};

static ABOUT_REQUESTED: AtomicBool = AtomicBool::new(false);
static WAKER: OnceLock<cpui::Waker> = OnceLock::new();

pub(crate) type WorkspaceSelection = Rc<Cell<Option<Result<PathBuf, ()>>>>;

pub(crate) fn set_application_icon() {
    static INITIALIZED: OnceLock<()> = OnceLock::new();
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    INITIALIZED.get_or_init(|| {
        let data = NSData::with_bytes(include_bytes!("../assets/gw.icns"));
        let icon = NSImage::initWithData(NSImage::alloc(), &data)
            .expect("embedded app icon must be a valid ICNS");
        unsafe {
            NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&icon));
        }
    });
}

pub(crate) fn show_workspace_dialog(
    ui: &cpui::Ui<'_>,
    dialog: &cpui::FileDialog,
    selection: &WorkspaceSelection,
) -> Option<()> {
    let mtm = MainThreadMarker::new()?;
    let handle = ui.window_handle().ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    let window = unsafe { handle.ns_view.cast::<NSView>().as_ref() }.window()?;
    if window.attachedSheet().is_some() {
        return Some(());
    }
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    panel.setCanCreateDirectories(true);
    panel.setAllowsMultipleSelection(false);
    if let Some(title) = &dialog.title {
        panel.setMessage(Some(&NSString::from_str(title)));
    }
    if let Some(url) = dialog.directory.as_ref().and_then(NSURL::from_directory_path) {
        panel.setDirectoryURL(Some(&url));
    }
    let waker = ui.waker();
    let selection = Rc::clone(selection);
    let picker = panel.clone();
    let completion = RcBlock::new(move |response: isize| {
        if response == NSModalResponseCancel {
            return;
        }
        let path = if response == NSModalResponseOK {
            picker.URL().and_then(|url| url.to_file_path())
        } else {
            None
        };
        selection.set(Some(path.ok_or(())));
        waker.wake();
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &completion);
    Some(())
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

unsafe impl Encode for CGRect {
    const ENCODING: Encoding = Encoding::Struct(
        "CGRect",
        &[
            Encoding::Struct("CGPoint", &[Encoding::Double, Encoding::Double]),
            Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]),
        ],
    );
}

pub(crate) fn align_window_buttons(ui: &cpui::Ui<'_>, height: f32) {
    if ui.title_bar_insets().height == 0.0 {
        return;
    }
    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    unsafe {
        let view = handle.ns_view.cast::<AnyObject>().as_ref();
        let window: *mut AnyObject = msg_send![view, window];
        let Some(window) = window.as_ref() else {
            return;
        };
        let close: *mut AnyObject = msg_send![window, standardWindowButton: 0_usize];
        let Some(close) = close.as_ref() else {
            return;
        };
        let titlebar: *mut AnyObject = msg_send![close, superview];
        let Some(titlebar) = titlebar.as_ref() else {
            return;
        };
        let container: *mut AnyObject = msg_send![titlebar, superview];
        let Some(container) = container.as_ref() else {
            return;
        };
        let height = f64::from(height);
        let mut frame: CGRect = msg_send![container, frame];
        if frame.height != height {
            frame.y += frame.height - height;
            frame.height = height;
            let _: () = msg_send![container, setFrame: frame];
        }
        let mut frame: CGRect = msg_send![titlebar, frame];
        if frame.y != 0.0 || frame.height != height {
            frame.y = 0.0;
            frame.height = height;
            let _: () = msg_send![titlebar, setFrame: frame];
        }
        for kind in [0_usize, 1, 2] {
            let button: *mut AnyObject = msg_send![window, standardWindowButton: kind];
            let Some(button) = button.as_ref() else {
                continue;
            };
            let mut frame: CGRect = msg_send![button, frame];
            let y = (height - frame.height) / 2.0;
            if frame.y != y {
                frame.y = y;
                let _: () = msg_send![button, setFrame: frame];
            }
        }
    }
}

pub(crate) fn clipboard_image_file(ui: &cpui::Ui<'_>) -> Option<std::path::PathBuf> {
    use std::ffi::{c_char, CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {
        static NSPasteboardTypeFileURL: &'static AnyObject;
    }

    ui.window_handle().ok()?;
    unsafe {
        let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        let items: *mut AnyObject = msg_send![board, pasteboardItems];
        let count: usize = msg_send![items.as_ref()?, count];
        if count != 1 {
            return None;
        }
        let value: *mut AnyObject = msg_send![board, stringForType: NSPasteboardTypeFileURL];
        let url: *mut AnyObject = msg_send![class!(NSURL), URLWithString: value.as_ref()?];
        let url = url.as_ref()?;
        let local: bool = msg_send![url, isFileURL];
        if !local {
            return None;
        }
        let path: *const c_char = msg_send![url, fileSystemRepresentation];
        if path.is_null() {
            return None;
        }
        Some(OsStr::from_bytes(CStr::from_ptr(path).to_bytes()).into())
    }
}

pub(crate) fn pen_cursor(ui: &mut cpui::Ui<'_>, active: bool) {
    if ui.window_handle().is_err() || !objc2::available!(macos = 11.0) {
        return;
    }
    let active = active && ui.window_focused();
    let entered = ui.local_mut(
        "canvas_pen_cursor",
        || None::<objc2::rc::Retained<NSCursor>>,
        |cursor| {
            if !active {
                if cursor.take().is_some() {
                    NSCursor::arrowCursor().set();
                }
                return false;
            }
            let entered = cursor.is_none();
            if entered {
                let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str("pencil"), None,
                ) else {
                    return false;
                };
                *cursor = Some(NSCursor::initWithImage_hotSpot(
                    NSCursor::alloc(),
                    &image,
                    NSPoint::new(1.0, image.size().height - 1.0),
                ));
            }
            if let Some(cursor) = cursor {
                cursor.set();
            }
            entered
        },
    );
    if entered {
        ui.request_repaint();
    }
}

pub(crate) fn space_down(ui: &cpui::Ui<'_>) -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
    }

    const COMBINED_SESSION_STATE: i32 = 0;
    const SPACE_KEY: u16 = 49;
    ui.window_handle().is_ok()
        && unsafe { CGEventSourceKeyState(COMBINED_SESSION_STATE, SPACE_KEY) }
}

pub(crate) fn about_requested(ui: &cpui::Ui<'_>) -> bool {
    if WAKER.get().is_none() && ui.window_handle().is_ok() {
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            let menu: *mut AnyObject = msg_send![app, mainMenu];
            if !delegate.is_null() && !menu.is_null() {
                let count: isize = msg_send![menu, numberOfItems];
                for index in 0..count {
                    let item: *mut AnyObject = msg_send![menu, itemAtIndex: index];
                    let submenu: *mut AnyObject = msg_send![item, submenu];
                    if submenu.is_null() {
                        continue;
                    }
                    let count: isize = msg_send![submenu, numberOfItems];
                    for index in 0..count {
                        let item: *mut AnyObject = msg_send![submenu, itemAtIndex: index];
                        let action: Option<Sel> = msg_send![item, action];
                        if action != Some(sel!(orderFrontStandardAboutPanel:)) {
                            continue;
                        }
                        let selector = sel!(giorgioOpenAbout:);
                        let callback = std::mem::transmute::<
                            extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
                            Imp,
                        >(open_about);
                        if ffi::class_addMethod(
                            ffi::object_getClass(delegate).cast_mut(),
                            selector,
                            callback,
                            c"v@:@".as_ptr(),
                        )
                        .as_bool()
                        {
                            let _ = WAKER.set(ui.waker());
                            let _: () = msg_send![item, setTarget: delegate];
                            let _: () = msg_send![item, setAction: Some(selector)];
                        }
                    }
                }
            }
        }
    }
    ABOUT_REQUESTED.swap(false, Ordering::Relaxed)
}

extern "C-unwind" fn open_about(_: *mut AnyObject, _: Sel, _: *mut AnyObject) {
    ABOUT_REQUESTED.store(true, Ordering::Relaxed);
    if let Some(waker) = WAKER.get() {
        waker.wake();
    }
}
