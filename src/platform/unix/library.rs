//! Libraries that are only loaded once they are needed.

use std::ffi::{CStr, c_char, c_int, c_void};

/// Declares functions like `extern "C"` does, of a library that is loaded with
/// the first call and not at the start of Apex.
#[cfg(target_os = "linux")]
macro_rules! on_first_use {
    ($library:literal { $(
        pub fn $name:ident($($arg:ident: $type:ty),* $(,)?) $(-> $result:ty)?;
    )* }) => { $(
        pub unsafe fn $name($($arg: $type),*) $(-> $result)? {
            type Function = unsafe extern "C" fn($($type),*) $(-> $result)?;
            static FOUND: std::sync::OnceLock<Function> = std::sync::OnceLock::new();
            let name = concat!(stringify!($name), "\0");
            unsafe { FOUND.get_or_init(|| $crate::platform::unix::library::needed($library, name))($($arg),*) }
        }
    )* };
}
#[cfg(target_os = "linux")]
pub(crate) use on_first_use;

/// [`function`], when nothing goes without it. `name` ends with a zero.
#[cfg(target_os = "linux")]
pub unsafe fn needed<F>(library: &CStr, name: &str) -> F {
    let name = CStr::from_bytes_with_nul(name.as_bytes()).expect("a zero at the end");
    unsafe { function(library, name) }.unwrap_or_else(|| {
        eprintln!(
            "Apex needs {}, which is not here",
            library.to_string_lossy()
        );
        std::process::exit(1)
    })
}

/// A function of a library, which need not be there. `F` has to be the type of
/// it.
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
