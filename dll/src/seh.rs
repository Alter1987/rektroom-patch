//! The SEH guard from `shim/seh.c`: run a closure, and learn whether a structured exception (such as
//! an access violation from a bad game pointer) interrupted it.

use std::ffi::c_void;

extern "C" {
    fn rektroom_seh_try(body: extern "C" fn(*mut c_void) -> i32, ctx: *mut c_void) -> i32;
}

extern "C" fn trampoline<F: FnMut()>(ctx: *mut c_void) -> i32 {
    // Safety: `ctx` is the `&mut F` passed by `guard`, valid for this call.
    let f = unsafe { &mut *(ctx as *mut F) };
    f();
    0
}

/// Runs `body` under a structured-exception guard. Returns true if it finished, false if a
/// structured exception was caught (in which case `body`'s effects stop at the faulting point).
pub fn guard<F: FnMut()>(mut body: F) -> bool {
    unsafe { rektroom_seh_try(trampoline::<F>, &mut body as *mut F as *mut c_void) != 0 }
}
