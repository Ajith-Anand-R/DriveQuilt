//! Native Windows file-operation, listing, MFT/USN, and disk-usage engine modules
//! vendored from MIT-licensed `gelenmedya/rustyfiles` (`crates/rf-win` @
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`).

#[cfg(windows)]
pub mod collate;
#[cfg(windows)]
pub mod datefmt;
#[cfg(windows)]
pub mod diskusage;
#[cfg(windows)]
pub mod dock;
#[cfg(windows)]
pub mod drives;
#[cfg(windows)]
pub mod duplicates;
#[cfg(windows)]
pub mod encoding;
#[cfg(windows)]
pub mod engine_guard;
#[cfg(windows)]
pub mod fastcopy;
#[cfg(windows)]
pub mod fastdelete;
#[cfg(windows)]
pub mod fastrecycle;
#[cfg(windows)]
pub mod fileinfo;
#[cfg(windows)]
pub mod fileops;
#[cfg(windows)]
pub mod foldersize;
#[cfg(windows)]
pub mod fp_guard;
#[cfg(windows)]
pub mod hash;
#[cfg(windows)]
pub mod holders;
#[cfg(windows)]
pub mod journal;
#[cfg(windows)]
pub mod junction;
#[cfg(windows)]
pub mod listing;
#[cfg(windows)]
pub mod localized;
#[cfg(windows)]
pub mod mft;
#[cfg(windows)]
pub mod netprobe;
#[cfg(windows)]
pub mod organize;
#[cfg(windows)]
pub mod osver;
#[cfg(windows)]
pub mod protected;
#[cfg(windows)]
pub mod recycle;
#[cfg(windows)]
pub mod search;
#[cfg(windows)]
pub mod security;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
pub mod sta;
#[cfg(windows)]
pub mod syncroots;
pub mod tr;
#[cfg(windows)]
pub mod tree_watch;
#[cfg(windows)]
pub mod usn;
#[cfg(windows)]
pub mod wide;

// Minimal explicit-error stubs for excluded GUI / shell-namespace / desktop modules.
#[cfg(windows)]
pub(crate) mod shellfolder {
    use anyhow::{Result, anyhow};
    use windows::Win32::UI::Shell::IShellItem;
    pub fn is_namespace_name(_name: &str) -> bool {
        false
    }
    pub fn bind(_name: &str) -> Result<IShellItem> {
        Err(anyhow!("shell namespace paths are excluded from rf-win-ops"))
    }
    pub fn all_gone(_paths: &[std::path::PathBuf]) -> bool {
        false
    }
    #[cfg(test)]
    pub fn id_list(_name: &str) -> Result<Vec<u8>> {
        Err(anyhow!("shell namespace id_list excluded from rf-win-ops"))
    }
}

#[cfg(windows)]
pub(crate) mod sysstatus {
    pub mod network {
        use std::net::IpAddr;
        use windows::Win32::Networking::WinSock::{
            AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
        };
        pub fn ip_of(addr: &SOCKET_ADDRESS) -> Option<IpAddr> {
            if addr.lpSockaddr.is_null() {
                return None;
            }
            // SAFETY: callers pass OS-populated SOCKET_ADDRESS with checked family & length.
            unsafe {
                match (*addr.lpSockaddr).sa_family {
                    AF_INET if addr.iSockaddrLength >= size_of::<SOCKADDR_IN>() as i32 => {
                        let s = &*(addr.lpSockaddr.cast::<SOCKADDR_IN>());
                        Some(IpAddr::V4(std::net::Ipv4Addr::from(
                            u32::from_be(s.sin_addr.S_un.S_addr),
                        )))
                    }
                    AF_INET6 if addr.iSockaddrLength >= size_of::<SOCKADDR_IN6>() as i32 => {
                        let s = &*(addr.lpSockaddr.cast::<SOCKADDR_IN6>());
                        Some(IpAddr::V6(std::net::Ipv6Addr::from(s.sin6_addr.u.Byte)))
                    }
                    _ => None,
                }
            }
        }
    }
}

#[cfg(windows)]
pub(crate) mod plm {
    pub fn family_of_aumid(_aumid: &str) -> Option<&'static str> {
        None
    }
}

#[cfg(windows)]
pub(crate) mod ctxmenu {
    use anyhow::{Result, anyhow};
    use std::path::{Path, PathBuf};
    use windows::Win32::Foundation::HWND;
    pub enum ShellTarget {
        #[allow(dead_code)]
        Background(PathBuf),
    }
    pub fn invoke_verb(
        _owner: HWND,
        _target: &ShellTarget,
        _verb: &str,
        _pos: (i32, i32),
    ) -> Result<()> {
        Err(anyhow!("GUI context menu verbs are excluded from rf-win-ops"))
    }
    #[cfg(test)]
    pub fn parse(_path: &Path) -> Result<()> {
        Err(anyhow!("GUI context menu parsing is excluded from rf-win-ops"))
    }
}

#[cfg(windows)]
pub(crate) mod dnd {
    use anyhow::{Result, anyhow};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::DROPEFFECT;
    pub fn drag_data(
        _owner: HWND,
        _ui_thread: u32,
        _data: IDataObject,
        _effect: DROPEFFECT,
    ) -> Result<DROPEFFECT> {
        Err(anyhow!("GUI drag-and-drop is excluded from rf-win-ops"))
    }
    #[cfg(test)]
    pub fn data_object(_paths: &[std::path::PathBuf]) -> Result<IDataObject> {
        Err(anyhow!("GUI drag-and-drop is excluded from rf-win-ops"))
    }
}

#[cfg(windows)]
pub(crate) mod sendto {
    use anyhow::{Result, anyhow};
    use std::path::Path;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::DROPEFFECT;
    pub fn drop_data(
        _owner: HWND,
        _dir: &Path,
        _data: &IDataObject,
        _effect: DROPEFFECT,
    ) -> Result<()> {
        Err(anyhow!("GUI sendto drop is excluded from rf-win-ops"))
    }
}
