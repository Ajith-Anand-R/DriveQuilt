//! Isolated Phase 0 dependency compatibility probe.
//!
//! Confirms that core storage, database (bundled SQLite + FTS5), crypto,
//! OAuth2, credential storage, and local HTTP crates resolve and compile
//! together under Rust 2024. Not production code.

#[test]
fn sqlite_fts5_is_compiled_in() -> rusqlite::Result<()> {
    let conn = rusqlite::Connection::open_in_memory()?;
    conn.execute_batch(
        "CREATE VIRTUAL TABLE files_fts USING fts5(name, path);
         INSERT INTO files_fts(name, path) VALUES ('report.pdf', '/gdrive/report.pdf');",
    )?;
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM files_fts WHERE files_fts MATCH 'report'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(count, 1);
    Ok(())
}

#[test]
fn blake3_and_xchacha20poly1305_link() {
    use chacha20poly1305::aead::{Aead, KeyInit};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};

    let digest = blake3::hash(b"alpha-nexus-phase0");
    assert_eq!(digest.as_bytes().len(), 32);

    let key = *digest.as_bytes();
    let cipher = XChaCha20Poly1305::new((&key).into());
    let nonce = XNonce::from([0u8; 24]);
    let ct = cipher.encrypt(&nonce, b"hello".as_ref()).expect("encrypt");
    let pt = cipher.decrypt(&nonce, ct.as_ref()).expect("decrypt");
    assert_eq!(pt, b"hello");
}
