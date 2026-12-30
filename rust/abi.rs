//! The v1 C header, plus a single owner for each SDK-allocated reply.
use crate::{issues, wire, Code, Error, Result, Value};
use std::ffi::c_void;
use std::ptr::{self, NonNull};

pub(crate) type Ptr = *mut c_void;
pub(crate) type Out = *mut Ptr;
pub(crate) type Reply = *mut Slice;

#[repr(C)]
pub(crate) struct Slice {
    data: *const u8,
    len: usize,
}
impl Slice {
    // Input descriptors are used only as arguments to synchronous foreign calls.
    pub(crate) fn borrow(data: &[u8]) -> Self {
        Self {
            data: data.as_ptr(),
            len: data.len(),
        }
    }
}

extern "C" {
    fn rynt_v1_bytes_drop(reply: Reply);
    pub fn rynt_v1_program_drop(p: Ptr);
    pub fn rynt_v1_instance_drop(p: Ptr);
    pub fn rynt_v1_load(packet: Slice, limits: Slice, out: Out, r: Reply) -> u32;
    pub fn rynt_v1_describe(p: Ptr, r: Reply) -> u32;
    pub fn rynt_v1_start(p: Ptr, params: Slice, out: Out, r: Reply) -> u32;
    pub fn rynt_v1_restore(p: Ptr, snapshot: Slice, out: Out, r: Reply) -> u32;
    pub fn rynt_v1_feed(i: Ptr, before: i64, events: Slice, r: Reply) -> u32;
    pub fn rynt_v1_step(i: Ptr, r: Reply) -> u32;
    pub fn rynt_v1_observe(i: Ptr, id: Slice, r: Reply) -> u32;
    pub fn rynt_v1_snapshot(i: Ptr, r: Reply) -> u32;
    pub fn rynt_v1_fork(i: Ptr, out: Out, r: Reply) -> u32;
}

#[cfg(feature = "dev")]
extern "C" {
    pub fn rynt_v1_document_drop(d: Ptr);
    pub fn rynt_v1_open(policy: Slice, limits: Slice, saved: Slice, out: Out, r: Reply) -> u32;
    pub fn rynt_v1_read(d: Ptr, r: Reply) -> u32;
    pub fn rynt_v1_check(d: Ptr, base: Slice, draft: Slice, r: Reply) -> u32;
    pub fn rynt_v1_commit(d: Ptr, base: Slice, draft: Slice, r: Reply) -> u32;
    pub fn rynt_v1_build(d: Ptr, base: Slice, r: Reply) -> u32;
    pub fn rynt_v1_save(d: Ptr, base: Slice, r: Reply) -> u32;
    pub fn rynt_v1_check_coverage(
        d: Ptr,
        base: Slice,
        receiver: Slice,
        required: Slice,
        r: Reply,
    ) -> u32;
    pub fn rynt_v1_replay(
        d: Ptr,
        base: Slice,
        i: Ptr,
        scope: Slice,
        limits: Slice,
        r: Reply,
    ) -> u32;
}

struct Owned(Slice);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: only the return slot of one SDK call creates an Owned.
        unsafe { rynt_v1_bytes_drop(&mut self.0) }
    }
}

pub(crate) fn bytes(f: impl FnOnce(Reply) -> u32) -> Result<Vec<u8>> {
    let mut reply = Owned(Slice {
        data: ptr::null(),
        len: 0,
    });
    let status = f(&mut reply.0);
    let b = &reply.0;
    let copied = if b.len == 0 {
        Vec::new()
    } else {
        if b.data.is_null() || b.len > isize::MAX as usize {
            return Err(Error::protocol());
        }
        // SAFETY: the trusted SDK owns this exact span until the reply drops.
        unsafe { std::slice::from_raw_parts(b.data, b.len) }.to_vec()
    };
    let code = match status {
        0 => return Ok(copied),
        1 => Code::Invalid,
        2 => Code::Unsupported,
        3 => Code::Denied,
        4 => Code::Conflict,
        5 => Code::Limit,
        _ => Code::Internal,
    };
    let issues = if copied.is_empty() {
        Vec::new()
    } else {
        issues(&wire::decode(&copied)?)?
    };
    Err(Error { code, issues })
}
pub(crate) fn value(f: impl FnOnce(Reply) -> u32) -> Result<Value> {
    wire::decode(&bytes(f)?)
}
pub(crate) fn create(f: impl FnOnce(Out, Reply) -> u32) -> Result<Handle> {
    let mut out = ptr::null_mut();
    bytes(|reply| f(&mut out, reply))?;
    NonNull::new(out).ok_or_else(Error::protocol)
}
pub(crate) type Handle = NonNull<c_void>;
