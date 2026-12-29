//! Libraries that are only loaded once they are needed, and need not be there.

use std::ffi::{CStr, c_char, c_int, c_void};

/// A function of a library. `F` has to be the type of it.
pub unsafe fn function<F>(library: &CStr, name: &CStr) -> Option<F> {
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    unsafe {
        let library = dlopen(library.as_ptr(), RTLD_LAZY);
        let function = if library.is_null() {
            library
        } else {
            dlsym(library, name.as_ptr())
        };
        if function.is_null() {
            crate::dlog!("library: no {name:?} here");
            return None;
        }
        Some(std::mem::transmute_copy(&function))
    }
}
