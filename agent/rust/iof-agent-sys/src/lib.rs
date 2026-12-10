//! Raw bindings to the IoF agent core, the C functions of `agent/core/include/iof/`
//! (design/rust-bindings.md). The build script compiles the core with the target's C compiler,
//! under the firmware's flags and settings from the environment. `iof-agent` is the safe
//! API over these.
#![no_std]
#![allow(non_camel_case_types, non_upper_case_globals)]

/// A declared flag, `enum iof_flag` in C, which the core is built to pass as an unsigned
/// int. Its values are the `IOF_FLAG_` constants.
pub type iof_flag = core::ffi::c_uint;

include!("bindings.rs");
include!(concat!(env!("OUT_DIR"), "/flags.rs"));

unsafe extern "C" {
    /// The firmware defines this when it declares a restart flag (iof/flags.h).
    pub fn iof_app_restart_pending(flag: iof_flag, reason: iof_reason);
}
