//! C ABI used by Dart. One process-wide session.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;

use crate::session;

/// Run one JSON request against the desktop session. The caller frees the
/// returned string with `bd_free`.
#[unsafe(no_mangle)]
pub extern "C" fn bd_call(request: *const c_char) -> *mut c_char {
    let text = if request.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(request) }
            .to_string_lossy()
            .into_owned()
    };
    let response = session::call_guarded(&text);
    CString::new(response)
        .unwrap_or_else(|_| {
            CString::new(r#"{"ok":false,"code":"E_SETUP","message":"response contained a nul"}"#)
                .expect("static")
        })
        .into_raw()
}

/// Release a string returned by `bd_call`.
#[unsafe(no_mangle)]
pub extern "C" fn bd_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}
