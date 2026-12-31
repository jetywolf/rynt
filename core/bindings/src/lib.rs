//! Platform C ABI for sdk/v1/rynt*.h. The same functions run in wasm32.
//!
//! # Safety
//! All exports require the header's ownership/threading contract. Arguments
//! remain valid for one call. Live handles come from this library, instance
//! mutations have exclusive access, outputs are writable and do not alias
//! inputs or each other. Drop functions take ownership exactly once.
#![deny(unsafe_op_in_unsafe_fn)]
#![allow(clippy::missing_safety_doc)] // The single ABI contract above applies to all exports.

#[cfg(feature = "dev")]
use rynt::bindings::Editor;
use rynt::{bindings as api, Code, Instance, Program, Result};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    ptr, slice,
};

#[repr(C)]
pub struct Bytes {
    data: *const u8,
    len: usize,
}
impl Bytes {
    const EMPTY: Self = Self {
        data: ptr::null(),
        len: 0,
    };
    unsafe fn read(&self) -> Result<&[u8]> {
        if self.len == 0 {
            return Ok(&[]);
        }
        if self.data.is_null() || self.len > isize::MAX as usize {
            return Err(api::bad_argument());
        }
        // SAFETY: the caller lends this entire initialized range until return.
        Ok(unsafe { slice::from_raw_parts(self.data, self.len) })
    }
    fn owned(v: Vec<u8>) -> Self {
        if v.is_empty() {
            return Self::EMPTY;
        }
        Self {
            len: v.len(),
            data: Box::into_raw(v.into_boxed_slice()).cast(),
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn rynt_v1_bytes_drop(reply: *mut Bytes) {
    if let Some(reply) = unsafe { reply.as_mut() } {
        let saved = std::mem::replace(reply, Bytes::EMPTY);
        if !saved.data.is_null() {
            let raw = ptr::slice_from_raw_parts_mut(saved.data.cast_mut(), saved.len);
            // SAFETY: this is precisely the Box<[u8]> made by Bytes::owned.
            drop(unsafe { Box::from_raw(raw) });
        }
    }
}

macro_rules! drop_handle {
    ($name:ident, $ty:ty) => {
        #[no_mangle]
        pub unsafe extern "C" fn $name(p: *mut $ty) {
            // SAFETY: create() hands out one unique Box for this handle.
            if !p.is_null() {
                drop(unsafe { Box::from_raw(p) });
            }
        }
    };
}
drop_handle!(rynt_v1_program_drop, Program);
drop_handle!(rynt_v1_instance_drop, Instance);
#[cfg(feature = "dev")]
drop_handle!(rynt_v1_document_drop, Editor);

unsafe fn call(reply: *mut Bytes, body: impl FnOnce() -> Result<Vec<u8>>) -> u32 {
    if reply.is_null() {
        return 1;
    }
    unsafe {
        reply.write(Bytes::EMPTY);
    }
    let result = catch_unwind(AssertUnwindSafe(|| match body() {
        Ok(bytes) => (0, Bytes::owned(bytes)),
        Err(e) => {
            let code = match e.code {
                Code::Invalid => 1,
                Code::Unsupported => 2,
                Code::Denied => 3,
                Code::Conflict => 4,
                Code::Limit => 5,
                Code::Internal => 6,
            };
            (code, Bytes::owned(api::failure(&e)))
        }
    }));
    match result {
        Ok((code, bytes)) => {
            unsafe {
                reply.write(bytes);
            }
            code
        }
        Err(_) => 6,
    }
}
unsafe fn create<T>(out: *mut *mut T, reply: *mut Bytes, body: impl FnOnce() -> Result<T>) -> u32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    unsafe {
        call(reply, || {
            if out.is_null() {
                return Err(api::bad_argument());
            }
            out.write(Box::into_raw(Box::new(body()?)));
            Ok(vec![])
        })
    }
}

// SAFETY: all pointer borrows below end inside the synchronous call. A null
// handle is rejected without dereferencing it. A document uses shared access
// even on commit, since the SDK itself synchronizes concurrent writers.
macro_rules! handle {
    ($p:ident) => {
        $p.as_ref().ok_or_else(api::bad_argument)?
    };
    (mut $p:ident) => {
        $p.as_mut().ok_or_else(api::bad_argument)?
    };
}

// Native callers pass slices by value. JS always passes the address of a
// two-word descriptor, independent of how rustc lowers aggregate arguments.
#[cfg(not(target_arch = "wasm32"))]
type Input = Bytes;
#[cfg(target_arch = "wasm32")]
#[repr(transparent)]
pub struct Input(*const Bytes);
#[cfg(target_arch = "wasm32")]
impl Input {
    unsafe fn read(&self) -> Result<&[u8]> {
        unsafe { self.0.as_ref().ok_or_else(api::bad_argument)?.read() }
    }
}

#[no_mangle]
pub unsafe extern "C" fn rynt_v1_load(
    packet: Input,
    limits: Input,
    out: *mut *mut Program,
    reply: *mut Bytes,
) -> u32 {
    unsafe { create(out, reply, || api::load(packet.read()?, limits.read()?)) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_describe(p: *const Program, reply: *mut Bytes) -> u32 {
    unsafe { call(reply, || api::describe(handle!(p))) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_start(
    p: *const Program,
    params: Input,
    out: *mut *mut Instance,
    reply: *mut Bytes,
) -> u32 {
    unsafe { create(out, reply, || api::start(handle!(p), params.read()?)) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_restore(
    p: *const Program,
    snapshot: Input,
    out: *mut *mut Instance,
    reply: *mut Bytes,
) -> u32 {
    unsafe { create(out, reply, || handle!(p).restore(snapshot.read()?)) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_feed(
    i: *mut Instance,
    before: i64,
    events: Input,
    reply: *mut Bytes,
) -> u32 {
    unsafe { call(reply, || api::feed(handle!(mut i), before, events.read()?)) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_step(i: *mut Instance, reply: *mut Bytes) -> u32 {
    unsafe { call(reply, || api::step(handle!(mut i))) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_observe(i: *const Instance, id: Input, reply: *mut Bytes) -> u32 {
    unsafe { call(reply, || api::observe(handle!(i), id.read()?)) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_snapshot(i: *const Instance, reply: *mut Bytes) -> u32 {
    unsafe { call(reply, || handle!(i).snapshot()) }
}
#[no_mangle]
pub unsafe extern "C" fn rynt_v1_fork(
    i: *const Instance,
    out: *mut *mut Instance,
    reply: *mut Bytes,
) -> u32 {
    unsafe { create(out, reply, || handle!(i).fork()) }
}

#[cfg(feature = "dev")]
mod development {
    use super::*;

    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_open(
        policy: Input,
        limits: Input,
        saved: Input,
        out: *mut *mut Editor,
        reply: *mut Bytes,
    ) -> u32 {
        unsafe {
            create(out, reply, || {
                Editor::open(policy.read()?, limits.read()?, saved.read()?)
            })
        }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_read(d: *const Editor, reply: *mut Bytes) -> u32 {
        unsafe { call(reply, || handle!(d).read()) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_check(
        d: *const Editor,
        base: Input,
        next: Input,
        reply: *mut Bytes,
    ) -> u32 {
        unsafe { call(reply, || handle!(d).check(base.read()?, next.read()?)) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_commit(
        d: *mut Editor,
        base: Input,
        next: Input,
        reply: *mut Bytes,
    ) -> u32 {
        unsafe { call(reply, || handle!(d).commit(base.read()?, next.read()?)) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_build(
        d: *const Editor,
        base: Input,
        reply: *mut Bytes,
    ) -> u32 {
        unsafe { call(reply, || handle!(d).build(base.read()?)) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_save(d: *const Editor, base: Input, reply: *mut Bytes) -> u32 {
        unsafe { call(reply, || handle!(d).save(base.read()?)) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_check_coverage(
        d: *const Editor,
        base: Input,
        receiver: Input,
        required: Input,
        reply: *mut Bytes,
    ) -> u32 {
        unsafe {
            call(reply, || {
                handle!(d).coverage(base.read()?, receiver.read()?, required.read()?)
            })
        }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rynt_v1_replay(
        d: *const Editor,
        base: Input,
        i: *const Instance,
        scope: Input,
        limits: Input,
        reply: *mut Bytes,
    ) -> u32 {
        unsafe {
            call(reply, || {
                handle!(d).replay(base.read()?, handle!(i), scope.read()?, limits.read()?)
            })
        }
    }
}

// Private Wasm transport. One 8-byte-aligned frame per call, including
// indirect by-value C slices, output slots and input bytes. No JS imports.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn rynt_frame_new(words: usize) -> *mut u64 {
    let mut buf = Vec::<u64>::new();
    if words == 0 || buf.try_reserve_exact(words).is_err() {
        return ptr::null_mut();
    }
    buf.resize(words, 0);
    Box::into_raw(buf.into_boxed_slice()) as *mut u64
}
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub unsafe extern "C" fn rynt_frame_drop(p: *mut u64, words: usize) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(p, words)) });
    }
}
