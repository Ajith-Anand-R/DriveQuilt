//! Minimal extracted subset of `rf-win/src/dock/startuser.rs` (`03ba0a3b34fe286dcbbce846059f08ed0445d697`, MIT).
//! Retains only `current_sid()` used by `fastrecycle`.

pub mod iconload {
    use std::path::PathBuf;
    pub fn package_dir(_family: &str) -> Option<PathBuf> {
        None
    }
}

pub mod startuser {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PWSTR;

    /// The text of the signed-in user's SID ("S-1-5-21-..."), from the process's token.
    pub fn current_sid() -> Option<String> {
        // SAFETY: queries the current process token, frees allocated buffers before return.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
            let sid = sid_of_token(token);
            let _ = CloseHandle(token);
            sid
        }
    }

    pub(crate) unsafe fn sid_of_token(token: HANDLE) -> Option<String> {
        unsafe {
            let mut need = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut need);
            if need == 0 || need > 4096 {
                return None;
            }
            let mut buf = vec![0u64; (need as usize).div_ceil(8)];
            GetTokenInformation(
                token,
                TokenUser,
                Some(buf.as_mut_ptr().cast()),
                need,
                &mut need,
            )
            .ok()?;
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
            let s = text.to_string().ok();
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            s
        }
    }
}
