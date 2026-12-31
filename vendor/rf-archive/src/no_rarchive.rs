//! Explicit disabled shim for the git-only `rarchive` RAR engine.
//!
//! `deny.toml` enforces `allow-git = []`, and the project owner approved excluding the
//! git-only `rarchive` dependency until its dependency chain and distribution terms are
//! reviewed. All other formats (ZIP, 7z, tar, gzip, zstd, bzip2, xz, ISO 9660, UDF) use
//! their real crates.io engines directly inside vendored `rf-archive`.

use std::io;
use std::path::Path;

pub(crate) const RAR_EXCLUDED_MSG: &str =
    "RAR archive support is excluded (optional git-only rarchive dependency awaiting review)";

#[derive(Debug)]
pub(crate) enum Error {
    NeedPassword,
    BadPassword,
    Unsupported(String),
    Io(io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedPassword => f.write_str("password required"),
            Self::BadPassword => f.write_str("incorrect password"),
            Self::Unsupported(msg) => f.write_str(msg),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) raw_name: Vec<u8>,
    pub(crate) size: u64,
    pub(crate) packed_size: u64,
    pub(crate) attributes: u64,
    pub(crate) algo: u8,
    pub(crate) is_dir: bool,
    pub(crate) is_link: bool,
    pub(crate) encrypted: bool,
}

impl Entry {
    pub(crate) fn link_name_bytes(&self) -> Option<Vec<u8>> {
        None
    }
}

pub(crate) trait Sink {
    fn begin(&mut self, _entry: &Entry) -> io::Result<bool>;
    fn data(&mut self, _data: &[u8]) -> io::Result<()>;
    fn end(&mut self, _entry: &Entry) -> io::Result<()>;
}

pub(crate) struct Archive;

impl Archive {
    pub(crate) fn open(_path: &Path) -> Result<Self, Error> {
        Err(Error::Unsupported(RAR_EXCLUDED_MSG.to_owned()))
    }

    pub(crate) fn open_with_password(_path: &Path, _password: Option<&str>) -> Result<Self, Error> {
        Err(Error::Unsupported(RAR_EXCLUDED_MSG.to_owned()))
    }

    pub(crate) fn can_extract(&self) -> bool {
        false
    }

    pub(crate) fn unsupported(&self) -> Option<(&Entry, Error)> {
        None
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &[]
    }

    pub(crate) fn needs_password(&self) -> bool {
        false
    }

    pub(crate) fn verify_password(&self) -> Result<(), Error> {
        Err(Error::Unsupported(RAR_EXCLUDED_MSG.to_owned()))
    }

    pub(crate) fn extract(&self, _sink: &mut dyn Sink) -> Result<(), Error> {
        Err(Error::Unsupported(RAR_EXCLUDED_MSG.to_owned()))
    }

    pub(crate) fn is_solid(&self) -> bool {
        false
    }
}
