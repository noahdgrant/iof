//! Registers the order of versions, `iof_version`, on every SQLite connection of this
//! process. The view of each group's members compares versions with it, and a connection
//! of sqlx's `Any` driver takes no collation of its own, so SQLite is asked to add it to
//! each connection it opens. PostgreSQL has the function `iof_version_key` in its place.

use std::ffi::{c_char, c_int, c_void};
use std::sync::Once;

use libsqlite3_sys as ffi;

use crate::conditions;

/// Registers it, once. Call this before opening a SQLite connection.
pub(super) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: `add` has the signature of an extension's entry point, and lives as
        // long as the process does.
        let registered = unsafe { ffi::sqlite3_auto_extension(Some(add)) };
        assert_eq!(registered, ffi::SQLITE_OK, "SQLite takes no extension");
    });
}

unsafe extern "C" fn add(
    database: *mut ffi::sqlite3,
    _error: *mut *mut c_char,
    _api: *const ffi::sqlite3_api_routines,
) -> c_int {
    const NAME: &[u8] = b"iof_version\0";
    // SAFETY: SQLite passes the connection it is opening, the name ends in a NUL, and
    // `compare` reads no argument of its own.
    unsafe {
        ffi::sqlite3_create_collation_v2(
            database,
            NAME.as_ptr().cast(),
            ffi::SQLITE_UTF8,
            std::ptr::null_mut(),
            Some(compare),
            None,
        )
    }
}

unsafe extern "C" fn compare(
    _: *mut c_void,
    left_length: c_int,
    left: *const c_void,
    right_length: c_int,
    right: *const c_void,
) -> c_int {
    // SAFETY: SQLite gives each text as a pointer and its length in bytes.
    let text = |bytes: *const c_void, length: c_int| unsafe {
        let length = usize::try_from(length).unwrap_or_default();
        String::from_utf8_lossy(std::slice::from_raw_parts(bytes.cast::<u8>(), length))
    };
    conditions::version_order(&text(left, left_length), &text(right, right_length)) as c_int
}
