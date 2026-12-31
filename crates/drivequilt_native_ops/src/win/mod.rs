//! Audited Windows native filesystem implementations.
//!
//! All `unsafe` Win32 calls in `drivequilt_native_ops` are confined strictly to this
//! module and its submodules. Every `unsafe` block documents its safety invariants.

#![allow(unsafe_code)]

pub(crate) mod fastcopy;
pub(crate) mod fastdelete;
pub(crate) mod listing;
pub(crate) mod recycle;
pub(crate) mod volumes;
pub(crate) mod wide;
