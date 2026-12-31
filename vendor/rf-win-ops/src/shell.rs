//! Minimal extracted subset of `rf-win/src/shell.rs` (`03ba0a3b34fe286dcbbce846059f08ed0445d697`, MIT).
//! Retains only `ensure_com` and `notify_updated` used by `fastcopy`, `fastdelete`, `fastrecycle`, and `fileops`.

use std::path::Path;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::UI::Shell::{SHCNE_UPDATEDIR, SHCNF_PATHW, SHChangeNotify};

/// Initializes an STA on the current thread (idempotent; errors ignored when already initialized).
pub fn ensure_com() {
    // SAFETY: standard COM apartment init on calling thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
}

/// Tells the Windows shell a directory changed so Explorer refreshes its view.
pub fn notify_updated(dir: &Path) {
    let w = crate::wide::wide(dir);
    // SAFETY: `w` is a NUL-terminated wide path read synchronously during the call.
    unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(w.as_ptr().cast()), None) };
}
