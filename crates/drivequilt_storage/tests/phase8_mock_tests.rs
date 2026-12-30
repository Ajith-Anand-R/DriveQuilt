//! Phase 8 integration and security tests for additional storage providers:
//! S3-compatible (Amazon S3 / Cloudflare R2 / Backblaze B2), `OneDrive`, Dropbox,
//! `SFTP`, read-only `HTTP(S)`, and `FTP`.

// Integration test harness only; production crates enforce `clippy::expect_used`.
#![allow(clippy::expect_used)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use drivequilt_auth::{CredentialId, InMemoryCredentialStore, OAuthClientConfig, TokenManager};
use drivequilt_core::{
    DriveQuiltError, EntryKind, OverwritePolicy, ProviderHealth, ProviderId, ProviderKind,
    ProviderPath, QuotaStatus,
};
use drivequilt_storage::{
    DropboxAuth, DropboxConfig, DropboxProvider, FTP_PLAINTEXT_WARNING, FtpConfig, FtpProvider,
    HttpAuth, HttpReadOnlyConfig, HttpReadOnlyProvider, NetworkPolicy, OneDriveAuth,
    OneDriveConfig, OneDriveProvider, S3CompatConfig, S3CompatFlavor, S3CompatProvider, SftpConfig,
    SftpHostKeyPolicy, SftpProvider, StorageProvider,
};
use drivequilt_testkit::{read_all_bytes, write_bytes};
use secrecy::SecretString;
use tokio::sync::Mutex;

async fn spawn_axum(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve axum");
    });
    format!("http://{addr}")
}

// ---------------------------------------------------------------------------
// 1. TLS / plaintext enforcement & config validation
// ---------------------------------------------------------------------------

#[test]
fn s3_enforces_https_and_validates_fields() {
    let id = ProviderId::new("s3-test").expect("id");

    // Plain http:// refused by default
    let err = S3CompatProvider::new(S3CompatConfig {
        id: id.clone(),
        display_name: "S3".to_owned(),
        flavor: S3CompatFlavor::S3,
        bucket: "my-bucket".to_owned(),
        region: "us-east-1".to_owned(),
        endpoint: Some("http://insecure.example.com".to_owned()),
        root: "/".to_owned(),
        path_style: true,
        access_key_id: "AKIAEXAMPLE".to_owned(),
        secret_access_key: SecretString::from("super-secret-s3-key"),
        session_token: None,
        allow_insecure_http: false,
        network: NetworkPolicy::default(),
    })
    .expect_err("must reject plain http");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));
    assert!(err.to_string().contains("http://"));

    // Unsupported scheme refused
    let err = S3CompatProvider::new(S3CompatConfig {
        id: id.clone(),
        display_name: "R2".to_owned(),
        flavor: S3CompatFlavor::CloudflareR2,
        bucket: "media".to_owned(),
        region: "auto".to_owned(),
        endpoint: Some("ftp://r2.example.com".to_owned()),
        root: "/".to_owned(),
        path_style: true,
        access_key_id: "AKIAEXAMPLE".to_owned(),
        secret_access_key: SecretString::from("secret"),
        session_token: None,
        allow_insecure_http: true,
        network: NetworkPolicy::default(),
    })
    .expect_err("must reject ftp scheme");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));

    // Empty bucket rejected
    let err = S3CompatProvider::new(S3CompatConfig {
        id,
        display_name: "B2".to_owned(),
        flavor: S3CompatFlavor::BackblazeB2,
        bucket: "   ".to_owned(),
        region: "us-west-004".to_owned(),
        endpoint: Some("https://s3.us-west-004.backblazeb2.com".to_owned()),
        root: "/".to_owned(),
        path_style: true,
        access_key_id: "key".to_owned(),
        secret_access_key: SecretString::from("secret"),
        session_token: None,
        allow_insecure_http: false,
        network: NetworkPolicy::default(),
    })
    .expect_err("must reject empty bucket");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));
}

#[test]
fn http_ro_enforces_https_and_rejects_query_or_bad_scheme() {
    let id = ProviderId::new("http-ro").expect("id");

    let err = HttpReadOnlyProvider::new(HttpReadOnlyConfig {
        id: id.clone(),
        display_name: "Mirror".to_owned(),
        endpoint: "http://example.com/files".to_owned(),
        root: "/".to_owned(),
        auth: HttpAuth::None,
        allow_insecure_http: false,
        network: NetworkPolicy::default(),
    })
    .expect_err("must reject plain http");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));

    let err = HttpReadOnlyProvider::new(HttpReadOnlyConfig {
        id: id.clone(),
        display_name: "Mirror".to_owned(),
        endpoint: "https://example.com/files?token=abc".to_owned(),
        root: "/".to_owned(),
        auth: HttpAuth::None,
        allow_insecure_http: false,
        network: NetworkPolicy::default(),
    })
    .expect_err("must reject query string");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));

    let err = HttpReadOnlyProvider::new(HttpReadOnlyConfig {
        id,
        display_name: "Mirror".to_owned(),
        endpoint: "ftp://example.com/files".to_owned(),
        root: "/".to_owned(),
        auth: HttpAuth::None,
        allow_insecure_http: true,
        network: NetworkPolicy::default(),
    })
    .expect_err("must reject ftp scheme");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));
}

#[test]
fn ftp_refuses_without_explicit_plaintext_opt_in() {
    let id = ProviderId::new("ftp-legacy").expect("id");
    let err = FtpProvider::new(FtpConfig {
        id: id.clone(),
        display_name: "Legacy FTP".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 21,
        username: "user".to_owned(),
        password: SecretString::from("ftp-super-secret-pw"),
        root: "/".to_owned(),
        allow_insecure_plaintext: false,
        use_ftps: false,
    })
    .expect_err("must refuse ftp without opt-in");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));
    assert!(err.to_string().contains(FTP_PLAINTEXT_WARNING));
    assert!(!err.to_string().contains("ftp-super-secret-pw"));

    // Explicit opt-in succeeds
    let ftp = FtpProvider::new(FtpConfig {
        id,
        display_name: "Legacy FTP".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 2121,
        username: "user".to_owned(),
        password: SecretString::from("ftp-super-secret-pw"),
        root: "/".to_owned(),
        allow_insecure_plaintext: true,
        use_ftps: false,
    })
    .expect("opted-in ftp constructs");
    assert!(!ftp.capabilities().copy);
    assert!(!ftp.capabilities().rename);
    assert_eq!(ftp.descriptor().kind, ProviderKind::Ftp);
}

#[test]
fn sftp_validates_auth_exclusivity_and_defaults_to_strict_host_keys() {
    let id = ProviderId::new("nas-sftp").expect("id");

    let err = SftpProvider::new(SftpConfig {
        id: id.clone(),
        display_name: "NAS".to_owned(),
        host: "nas.local".to_owned(),
        port: 22,
        root: "/data".to_owned(),
        username: "alice".to_owned(),
        key_path: Some(PathBuf::from("/home/alice/.ssh/id_ed25519")),
        password: Some(SecretString::from("should-not-allow-both")),
        host_key_policy: SftpHostKeyPolicy::Strict,
    })
    .expect_err("must reject both key and password");
    assert!(matches!(err, DriveQuiltError::InvalidConfig { .. }));
    assert!(!err.to_string().contains("should-not-allow-both"));

    let sftp = SftpProvider::new(SftpConfig {
        id,
        display_name: "NAS".to_owned(),
        host: "nas.local".to_owned(),
        port: 22,
        root: "/data".to_owned(),
        username: "alice".to_owned(),
        key_path: None,
        password: Some(SecretString::from("sftp-pw-secret-999")),
        host_key_policy: SftpHostKeyPolicy::default(),
    })
    .expect("valid sftp");
    assert_eq!(sftp.host_key_policy(), SftpHostKeyPolicy::Strict);
    assert_eq!(sftp.descriptor().kind, ProviderKind::Sftp);
}

// ---------------------------------------------------------------------------
// 2. Secret redaction in Debug output
// ---------------------------------------------------------------------------

#[test]
fn debug_output_redacts_all_provider_secrets() {
    let s3_secret = "SECRET_S3_KEY_XYZ_123";
    let s3_tok = "SECRET_S3_SESSION_XYZ_456";
    let s3_cfg = S3CompatConfig {
        id: ProviderId::new("s3-dbg").expect("id"),
        display_name: "S3".to_owned(),
        flavor: S3CompatFlavor::CloudflareR2,
        bucket: "b".to_owned(),
        region: "auto".to_owned(),
        endpoint: Some("https://acct.r2.cloudflarestorage.com".to_owned()),
        root: "/".to_owned(),
        path_style: true,
        access_key_id: "AKIA_NONSECRET".to_owned(),
        secret_access_key: SecretString::from(s3_secret),
        session_token: Some(SecretString::from(s3_tok)),
        allow_insecure_http: false,
        network: NetworkPolicy::default(),
    };
    let s3_cfg_dbg = format!("{s3_cfg:?}");
    assert!(!s3_cfg_dbg.contains(s3_secret));
    assert!(!s3_cfg_dbg.contains(s3_tok));
    assert!(s3_cfg_dbg.contains("[REDACTED]"));
    let s3 = S3CompatProvider::new(s3_cfg).expect("s3");
    assert_eq!(s3.descriptor().kind, ProviderKind::CloudflareR2);
    assert!(!format!("{s3:?}").contains(s3_secret));

    let od_secret = "ONEDRIVE_ACCESS_TOKEN_SECRET_789";
    let od_cfg = OneDriveConfig {
        id: ProviderId::new("od-dbg").expect("id"),
        display_name: "OneDrive".to_owned(),
        root: "/".to_owned(),
        auth: OneDriveAuth::AccessToken(SecretString::from(od_secret)),
    };
    assert!(!format!("{od_cfg:?}").contains(od_secret));
    let od = OneDriveProvider::new(od_cfg).expect("onedrive");
    assert!(!format!("{od:?}").contains(od_secret));
    assert!(!od.capabilities().auth_refresh);

    let db_secret = "DROPBOX_ACCESS_TOKEN_SECRET_321";
    let db_cfg = DropboxConfig {
        id: ProviderId::new("db-dbg").expect("id"),
        display_name: "Dropbox".to_owned(),
        root: "/".to_owned(),
        auth: DropboxAuth::AccessToken(SecretString::from(db_secret)),
    };
    assert!(!format!("{db_cfg:?}").contains(db_secret));
    let db = DropboxProvider::new(db_cfg).expect("dropbox");
    assert!(!format!("{db:?}").contains(db_secret));
    assert!(!db.capabilities().auth_refresh);

    let sftp_secret = "SFTP_SECRET_PW_654";
    let sftp_cfg = SftpConfig {
        id: ProviderId::new("sftp-dbg").expect("id"),
        display_name: "SFTP".to_owned(),
        host: "example.com".to_owned(),
        port: 22,
        root: "/".to_owned(),
        username: "u".to_owned(),
        key_path: None,
        password: Some(SecretString::from(sftp_secret)),
        host_key_policy: SftpHostKeyPolicy::Strict,
    };
    assert!(!format!("{sftp_cfg:?}").contains(sftp_secret));
    let sftp = SftpProvider::new(sftp_cfg).expect("sftp");
    assert!(!format!("{sftp:?}").contains(sftp_secret));

    let http_secret = "HTTP_BEARER_SECRET_888";
    let http_cfg = HttpReadOnlyConfig {
        id: ProviderId::new("http-dbg").expect("id"),
        display_name: "HTTP".to_owned(),
        endpoint: "https://example.com".to_owned(),
        root: "/".to_owned(),
        auth: HttpAuth::Bearer(SecretString::from(http_secret)),
        allow_insecure_http: false,
        network: NetworkPolicy::default(),
    };
    assert!(!format!("{http_cfg:?}").contains(http_secret));
    let http = HttpReadOnlyProvider::new(http_cfg).expect("http");
    assert!(!format!("{http:?}").contains(http_secret));

    let ftp_secret = "FTP_SECRET_PW_777";
    let ftp_cfg = FtpConfig {
        id: ProviderId::new("ftp-dbg").expect("id"),
        display_name: "FTP".to_owned(),
        host: "example.com".to_owned(),
        port: 21,
        username: "u".to_owned(),
        password: SecretString::from(ftp_secret),
        root: "/".to_owned(),
        allow_insecure_plaintext: true,
        use_ftps: false,
    };
    assert!(!format!("{ftp_cfg:?}").contains(ftp_secret));
    let ftp = FtpProvider::new(ftp_cfg).expect("ftp");
    assert!(!format!("{ftp:?}").contains(ftp_secret));
}

#[test]
fn managed_oauth_providers_report_auth_refresh_and_redacted_debug() {
    let store = Arc::new(InMemoryCredentialStore::new());
    let tm = TokenManager::new(store, reqwest::Client::new());
    let client_secret = "OAUTH_CLIENT_SECRET_SHOULD_NOT_LEAK";
    let client = OAuthClientConfig::google_desktop(
        "demo-client-id".to_owned(),
        Some(SecretString::from(client_secret)),
    );
    let cred_id = CredentialId::for_provider_account("cloud", "acct-1");

    let od = OneDriveProvider::new(OneDriveConfig {
        id: ProviderId::new("od-managed").expect("id"),
        display_name: "OneDrive Managed".to_owned(),
        root: "/".to_owned(),
        auth: OneDriveAuth::Managed {
            token_manager: tm.clone(),
            credential_id: cred_id.clone(),
            oauth_client: client.clone(),
        },
    })
    .expect("od managed");
    assert!(od.capabilities().auth_refresh);
    assert_eq!(od.descriptor().kind, ProviderKind::OneDrive);
    assert!(!format!("{od:?}").contains(client_secret));

    let db = DropboxProvider::new(DropboxConfig {
        id: ProviderId::new("db-managed").expect("id"),
        display_name: "Dropbox Managed".to_owned(),
        root: "/".to_owned(),
        auth: DropboxAuth::Managed {
            token_manager: tm,
            credential_id: cred_id,
            oauth_client: client,
        },
    })
    .expect("db managed");
    assert!(db.capabilities().auth_refresh);
    assert_eq!(db.descriptor().kind, ProviderKind::Dropbox);
    assert!(!format!("{db:?}").contains(client_secret));
}

// ---------------------------------------------------------------------------
// 3. Honest capabilities: HTTP read-only & FTP
// ---------------------------------------------------------------------------

#[tokio::test]
async fn http_ro_advertises_read_only_and_rejects_mutations() {
    let http = HttpReadOnlyProvider::new(HttpReadOnlyConfig {
        id: ProviderId::new("mirror-ro").expect("id"),
        display_name: "Public Mirror".to_owned(),
        endpoint: "https://example.com".to_owned(),
        root: "/".to_owned(),
        auth: HttpAuth::None,
        allow_insecure_http: false,
        network: NetworkPolicy::default(),
    })
    .expect("http ro");

    let caps = http.capabilities();
    assert!(caps.read);
    assert!(caps.stat);
    assert!(!caps.write);
    assert!(!caps.list);
    assert!(!caps.create_dir);
    assert!(!caps.delete);
    assert!(!caps.copy);
    assert!(!caps.rename);

    let p = ProviderPath::parse("doc.txt").expect("path");
    let dst = ProviderPath::parse("doc2.txt").expect("path");

    assert!(matches!(
        http.list(&ProviderPath::root()).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        http.create_dir(&p).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        http.open_writer(&p, OverwritePolicy::Fail).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        http.delete_file(&p).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        http.delete_empty_dir(&p).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        http.copy(&p, &dst, OverwritePolicy::Fail).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        http.rename(&p, &dst, OverwritePolicy::Fail).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
}

#[tokio::test]
async fn ftp_rejects_unsupported_copy_and_rename() {
    let ftp = FtpProvider::new(FtpConfig {
        id: ProviderId::new("ftp-caps").expect("id"),
        display_name: "FTP".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 2121,
        username: "u".to_owned(),
        password: SecretString::from("p"),
        root: "/".to_owned(),
        allow_insecure_plaintext: true,
        use_ftps: false,
    })
    .expect("ftp");

    let a = ProviderPath::parse("a.txt").expect("a");
    let b = ProviderPath::parse("b.txt").expect("b");
    assert!(matches!(
        ftp.copy(&a, &b, OverwritePolicy::Fail).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert!(matches!(
        ftp.rename(&a, &b, OverwritePolicy::Fail).await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
}

// ---------------------------------------------------------------------------
// 4. Axum mock HTTP read-only contract test
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct MockHttpState {
    files: Arc<HashMap<String, Vec<u8>>>,
    required_bearer: Option<String>,
}

async fn mock_http_handler(
    State(st): State<MockHttpState>,
    method: Method,
    headers: HeaderMap,
    AxPath(path): AxPath<String>,
) -> Response {
    if let Some(expected) = &st.required_bearer {
        let want = format!("Bearer {expected}");
        let got = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if got != want {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }

    let key = path.trim_start_matches('/');
    let Some(data) = st.files.get(key) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    if method == Method::HEAD {
        return (
            StatusCode::OK,
            [
                (header::CONTENT_LENGTH, data.len().to_string()),
                (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
                (header::ETAG, "\"mock-etag-1\"".to_owned()),
            ],
        )
            .into_response();
    }

    if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok())
        && let Some(spec) = range_hdr.strip_prefix("bytes=")
    {
        let mut parts = spec.split('-');
        let start = parts
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let end = parts
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(data.len().saturating_sub(1))
            .min(data.len().saturating_sub(1));
        if start <= end && start < data.len() {
            let slice = data[start..=end].to_vec();
            return (
                StatusCode::PARTIAL_CONTENT,
                [
                    (
                        header::CONTENT_RANGE,
                        format!("bytes {start}-{end}/{}", data.len()),
                    ),
                    (header::CONTENT_LENGTH, slice.len().to_string()),
                ],
                slice,
            )
                .into_response();
        }
    }

    (
        StatusCode::OK,
        [(header::CONTENT_LENGTH, data.len().to_string())],
        data.clone(),
    )
        .into_response()
}

#[tokio::test]
async fn http_ro_mock_server_reads_stats_and_ranges() {
    let payload = b"Hello from DriveQuilt read-only HTTP mock server!";
    let mut files = HashMap::new();
    files.insert("notes/hello.txt".to_owned(), payload.to_vec());

    let state = MockHttpState {
        files: Arc::new(files),
        required_bearer: Some("test-bearer-token".to_owned()),
    };
    let app = Router::new()
        .route("/{*path}", get(mock_http_handler).head(mock_http_handler))
        .with_state(state);
    let base_url = spawn_axum(app).await;

    let provider = HttpReadOnlyProvider::new(HttpReadOnlyConfig {
        id: ProviderId::new("mock-http").expect("id"),
        display_name: "Mock HTTP".to_owned(),
        endpoint: base_url,
        root: "/".to_owned(),
        auth: HttpAuth::Bearer(SecretString::from("test-bearer-token")),
        allow_insecure_http: true,
        network: NetworkPolicy::default(),
    })
    .expect("http mock provider");

    assert_eq!(provider.health().await, ProviderHealth::Online);

    let file = ProviderPath::parse("notes/hello.txt").expect("path");
    assert!(provider.exists(&file).await.expect("exists"));
    let meta = provider.stat(&file).await.expect("stat");
    assert_eq!(meta.kind, EntryKind::File);
    assert_eq!(meta.size_bytes, Some(payload.len() as u64));

    let body = read_all_bytes(&provider, &file).await.expect("read all");
    assert_eq!(body.as_slice(), payload);

    let slice = provider.read_range(&file, 11..21).await.expect("range");
    assert_eq!(slice.as_ref(), b"DriveQuilt");

    let missing = ProviderPath::parse("notes/missing.txt").expect("missing");
    assert!(matches!(
        provider.stat(&missing).await,
        Err(DriveQuiltError::NotFound { .. })
    ));
}

// ---------------------------------------------------------------------------
// 5. Axum mock S3-compatible contract test
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct MockS3State {
    objects: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

async fn mock_s3_bucket(
    State(st): State<MockS3State>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let prefix = q.get("prefix").map_or("", String::as_str);
    let delimiter = q.get("delimiter").map_or("", String::as_str);
    let objects = st.objects.lock().await;

    let mut contents_xml = String::new();
    let mut common_prefixes = std::collections::BTreeSet::new();

    for (key, data) in objects.iter() {
        if !key.starts_with(prefix) {
            continue;
        }
        let rest = &key[prefix.len()..];
        if !delimiter.is_empty()
            && let Some(pos) = rest.find(delimiter)
        {
            common_prefixes.insert(format!("{}{}", prefix, &rest[..=pos]));
            continue;
        }
        if key == prefix && key.ends_with('/') {
            continue;
        }
        let entry_xml = format!(
            "<Contents><Key>{key}</Key><LastModified>2026-01-01T00:00:00Z</LastModified><Size>{}</Size><ETag>\"etag-{}\"</ETag><StorageClass>STANDARD</StorageClass></Contents>",
            data.len(),
            data.len()
        );
        contents_xml.push_str(&entry_xml);
    }

    let mut cp_xml = String::new();
    for cp in common_prefixes {
        use std::fmt::Write as _;
        let _ = write!(
            cp_xml,
            "<CommonPrefixes><Prefix>{cp}</Prefix></CommonPrefixes>"
        );
    }

    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
         <Name>test-bucket</Name>\
         <Prefix>{prefix}</Prefix>\
         <IsTruncated>false</IsTruncated>\
         {contents_xml}{cp_xml}\
         </ListBucketResult>"
    );
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/xml")],
        xml,
    )
        .into_response()
}

async fn mock_s3_object(
    State(st): State<MockS3State>,
    method: Method,
    headers: HeaderMap,
    AxPath((_bucket, key)): AxPath<(String, String)>,
    body: Bytes,
) -> Response {
    let mut objects = st.objects.lock().await;
    match method {
        Method::PUT => {
            if let Some(copy_src) = headers
                .get("x-amz-copy-source")
                .and_then(|v| v.to_str().ok())
            {
                let src_decoded = copy_src.trim_start_matches('/');
                let src_key = src_decoded.split_once('/').map_or(src_decoded, |(_, k)| k);
                let Some(data) = objects.get(src_key).cloned() else {
                    return StatusCode::NOT_FOUND.into_response();
                };
                let etag = format!("\"etag-{}\"", data.len());
                objects.insert(key, data);
                let xml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
                     <CopyObjectResult><ETag>{etag}</ETag></CopyObjectResult>"
                );
                return (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "application/xml")],
                    xml,
                )
                    .into_response();
            }
            let etag = format!("\"etag-{}\"", body.len());
            objects.insert(key, body.to_vec());
            (StatusCode::OK, [(header::ETAG, etag)]).into_response()
        }
        Method::HEAD => {
            let Some(data) = objects.get(&key) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            (
                StatusCode::OK,
                [
                    (header::CONTENT_LENGTH, data.len().to_string()),
                    (header::ETAG, format!("\"etag-{}\"", data.len())),
                ],
            )
                .into_response()
        }
        Method::GET => {
            let Some(data) = objects.get(&key) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok())
                && let Some(spec) = range_hdr.strip_prefix("bytes=")
            {
                let mut parts = spec.split('-');
                let start = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                let end = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(data.len().saturating_sub(1))
                    .min(data.len().saturating_sub(1));
                if start <= end && start < data.len() {
                    let slice = data[start..=end].to_vec();
                    return (
                        StatusCode::PARTIAL_CONTENT,
                        [
                            (
                                header::CONTENT_RANGE,
                                format!("bytes {start}-{end}/{}", data.len()),
                            ),
                            (header::CONTENT_LENGTH, slice.len().to_string()),
                        ],
                        slice,
                    )
                        .into_response();
                }
            }
            (
                StatusCode::OK,
                [
                    (header::CONTENT_LENGTH, data.len().to_string()),
                    (header::ETAG, format!("\"etag-{}\"", data.len())),
                ],
                data.clone(),
            )
                .into_response()
        }
        Method::DELETE => {
            objects.remove(&key);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

#[tokio::test]
async fn s3_compat_mock_server_crud_quota_and_conflicts() {
    let state = MockS3State::default();
    let app = Router::new()
        .route("/{bucket}", get(mock_s3_bucket))
        .route("/{bucket}/", get(mock_s3_bucket))
        .route("/{bucket}/{*key}", any(mock_s3_object))
        .with_state(state);
    let base_url = spawn_axum(app).await;

    let provider = S3CompatProvider::new(S3CompatConfig {
        id: ProviderId::new("mock-b2").expect("id"),
        display_name: "Mock Backblaze B2".to_owned(),
        flavor: S3CompatFlavor::BackblazeB2,
        bucket: "test-bucket".to_owned(),
        region: "us-west-004".to_owned(),
        endpoint: Some(base_url),
        root: "/".to_owned(),
        path_style: true,
        access_key_id: "MOCKKEY".to_owned(),
        secret_access_key: SecretString::from("MOCKSECRET"),
        session_token: None,
        allow_insecure_http: true,
        network: NetworkPolicy::default(),
    })
    .expect("s3 mock provider");

    assert_eq!(provider.descriptor().kind, ProviderKind::BackblazeB2);
    assert_eq!(provider.flavor(), S3CompatFlavor::BackblazeB2);
    assert_eq!(provider.health().await, ProviderHealth::Online);

    // Honest QuotaStatus::Unlimited with no fake numbers
    let quota = provider.quota().await.expect("quota");
    assert_eq!(quota.status, QuotaStatus::Unlimited);
    assert_eq!(quota.total_bytes, None);
    assert_eq!(quota.used_bytes, None);
    assert_eq!(quota.available_bytes, None);

    // Write + stat + range read + full read
    let file = ProviderPath::parse("folder/data.txt").expect("path");
    let payload = b"S3-compatible object payload for DriveQuilt!";
    write_bytes(&provider, &file, payload, OverwritePolicy::Fail)
        .await
        .expect("write");

    assert!(provider.exists(&file).await.expect("exists"));
    let meta = provider.stat(&file).await.expect("stat");
    assert_eq!(meta.size_bytes, Some(payload.len() as u64));

    assert_eq!(
        read_all_bytes(&provider, &file).await.expect("read all"),
        payload
    );
    let range = provider.read_range(&file, 3..13).await.expect("range");
    assert_eq!(range.as_ref(), b"compatible");

    // OverwritePolicy::Fail protects existing object
    assert!(matches!(
        write_bytes(&provider, &file, b"clobber", OverwritePolicy::Fail).await,
        Err(DriveQuiltError::AlreadyExists { .. })
    ));

    // Copy + list + non-empty dir guard + delete
    let copied = ProviderPath::parse("folder/copied.txt").expect("copied");
    provider
        .copy(&file, &copied, OverwritePolicy::Fail)
        .await
        .expect("copy");
    assert_eq!(
        read_all_bytes(&provider, &copied).await.expect("read copy"),
        payload
    );

    let dir = ProviderPath::parse("folder").expect("dir");
    let items = provider.list(&dir).await.expect("list");
    assert_eq!(items.len(), 2);
    assert!(matches!(
        provider.delete_empty_dir(&dir).await,
        Err(DriveQuiltError::DirectoryNotEmpty { .. })
    ));

    // S3 has no native rename capability; refusal must preserve the source.
    let moved = ProviderPath::parse("folder/moved.txt").expect("moved");
    assert!(matches!(
        provider
            .rename(&copied, &moved, OverwritePolicy::Fail)
            .await,
        Err(DriveQuiltError::UnsupportedOperation { .. })
    ));
    assert_eq!(
        read_all_bytes(&provider, &copied)
            .await
            .expect("read copied"),
        payload
    );
    assert!(!provider.exists(&moved).await.expect("moved absent"));

    provider.delete_file(&file).await.expect("delete file");
    provider.delete_file(&copied).await.expect("delete copied");
    assert!(!provider.exists(&file).await.expect("file gone"));

    let missing = ProviderPath::parse("folder/nope.txt").expect("missing");
    assert!(matches!(
        provider.stat(&missing).await,
        Err(DriveQuiltError::NotFound { .. })
    ));
}
