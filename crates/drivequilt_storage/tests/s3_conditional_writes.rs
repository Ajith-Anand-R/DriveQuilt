//! Loopback S3 wire contracts; these do not certify live cloud accounts.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use drivequilt_core::{DriveQuiltError, OverwritePolicy, ProviderId, ProviderPath};
use drivequilt_storage::{
    NetworkPolicy, S3CompatConfig, S3CompatFlavor, S3CompatProvider, StorageProvider,
};
use secrecy::SecretString;
use tokio::sync::Mutex;

type TestResult = Result<(), Box<dyn std::error::Error>>;
#[derive(Default)]
struct Store {
    objects: HashMap<String, Vec<u8>>,
    uploads: HashMap<String, BTreeMap<usize, Vec<u8>>>,
    conditions: Vec<(String, bool)>,
    race: bool,
    conflict: bool,
    abort_failure: bool,
    aborted: usize,
    multipart_commits: usize,
}
type Shared = Arc<Mutex<Store>>;

fn xml(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/xml")], body).into_response()
}

async fn request(
    State(shared): State<Shared>,
    method: Method,
    Path((_bucket, key)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let mut store = shared.lock().await;
    if method == Method::HEAD {
        return store.objects.get(&key).map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            |data| {
                (
                    StatusCode::OK,
                    [
                        (header::CONTENT_LENGTH, data.len().to_string()),
                        (header::ETAG, "\"fixture\"".to_owned()),
                    ],
                )
                    .into_response()
            },
        );
    }
    if let Some(upload) = query.get("uploadId") {
        if method == Method::DELETE {
            if store.abort_failure {
                return xml(
                    StatusCode::FORBIDDEN,
                    "<Error><Code>AccessDenied</Code></Error>".to_owned(),
                );
            }
            store.uploads.remove(upload);
            store.aborted += 1;
            return StatusCode::NO_CONTENT.into_response();
        }
        if method == Method::PUT {
            let Some(part) = query.get("partNumber").and_then(|value| value.parse().ok()) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let Some(parts) = store.uploads.get_mut(upload) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            parts.insert(part, body.to_vec());
            return (StatusCode::OK, [(header::ETAG, "\"part\"")]).into_response();
        }
    }
    if method == Method::POST && query.contains_key("uploads") {
        store.uploads.insert(key.clone(), BTreeMap::new());
        return xml(
            StatusCode::OK,
            format!(
                "<InitiateMultipartUploadResult><Bucket>bucket</Bucket><Key>{key}</Key><UploadId>{key}</UploadId></InitiateMultipartUploadResult>"
            ),
        );
    }
    if method == Method::PUT || (method == Method::POST && query.contains_key("uploadId")) {
        let conditional = headers
            .get(header::IF_NONE_MATCH)
            .is_some_and(|value| value == "*");
        store.conditions.push((key.clone(), conditional));
        if store.race {
            store
                .objects
                .insert(key.clone(), b"concurrent file".to_vec());
        }
        if conditional && (store.objects.contains_key(&key) || store.conflict) {
            let (status, code) = if store.conflict {
                (StatusCode::CONFLICT, "ConditionalRequestConflict")
            } else {
                (StatusCode::PRECONDITION_FAILED, "PreconditionFailed")
            };
            return xml(status, format!("<Error><Code>{code}</Code></Error>"));
        }
        if let Some(upload) = query.get("uploadId") {
            store.multipart_commits += 1;
            let Some(parts) = store.uploads.remove(upload) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let data = parts.into_values().flatten().collect();
            store.objects.insert(key.clone(), data);
            return xml(
                StatusCode::OK,
                format!(
                    "<CompleteMultipartUploadResult><Bucket>bucket</Bucket><Key>{key}</Key><ETag>\"complete\"</ETag></CompleteMultipartUploadResult>"
                ),
            );
        }
        if let Some(copy) = headers
            .get("x-amz-copy-source")
            .and_then(|value| value.to_str().ok())
        {
            let source = copy
                .trim_start_matches('/')
                .split_once('/')
                .map_or(copy, |(_, key)| key);
            let Some(data) = store.objects.get(source).cloned() else {
                return StatusCode::NOT_FOUND.into_response();
            };
            store.objects.insert(key, data);
            return xml(
                StatusCode::OK,
                "<CopyObjectResult><ETag>\"copied\"</ETag></CopyObjectResult>".to_owned(),
            );
        }
        store.objects.insert(key, body.to_vec());
        return (StatusCode::OK, [(header::ETAG, "\"written\"")]).into_response();
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

async fn fixture()
-> Result<(S3CompatProvider, Shared, tokio::task::JoinHandle<()>), Box<dyn std::error::Error>> {
    let state = Shared::default();
    let router = Router::new()
        .route(
            "/{bucket}",
            get(|| async {
                xml(
                    StatusCode::OK,
                    "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>"
                        .to_owned(),
                )
            }),
        )
        .route(
            "/{bucket}/",
            get(|| async {
                xml(
                    StatusCode::OK,
                    "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>"
                        .to_owned(),
                )
            }),
        )
        .route("/{bucket}/{*key}", any(request))
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, router).await {
            tracing::error!(%error, "test S3 server failed");
        }
    });
    let provider = S3CompatProvider::new(S3CompatConfig {
        id: ProviderId::new("s3-fixture")?,
        display_name: "S3 fixture".to_owned(),
        flavor: S3CompatFlavor::S3,
        bucket: "bucket".to_owned(),
        region: "us-east-1".to_owned(),
        endpoint: Some(endpoint),
        root: "/".to_owned(),
        path_style: true,
        access_key_id: "fixture-key".to_owned(),
        secret_access_key: SecretString::from("fixture-secret"),
        session_token: None,
        allow_insecure_http: true,
        network: NetworkPolicy::default(),
    })?;
    Ok((provider, state, server))
}

#[tokio::test]
async fn put_and_multipart_use_commit_time_conditions() -> TestResult {
    let (provider, shared, server) = fixture().await?;
    // Capability remains disabled until endpoint-specific rollout/live validation.
    assert!(!provider.capabilities().create_no_replace);
    for size in [1024usize, 12 * 1024 * 1024] {
        for policy in [
            OverwritePolicy::Fail,
            OverwritePolicy::Skip,
            OverwritePolicy::Overwrite,
        ] {
            for race in [false, true] {
                let key = format!("object-{size}-{policy:?}-{race}");
                let path = ProviderPath::parse(&key)?;
                let mut writer = provider.open_writer(&path, policy).await?;
                shared.lock().await.race = race;
                for _ in 0..(size / 1024) {
                    writer.write_chunk(Bytes::from(vec![0x5a; 1024])).await?;
                }
                let result = writer.finish().await;
                let store = shared.lock().await;
                let conditional = policy != OverwritePolicy::Overwrite;
                assert!(store.conditions.contains(&(key.clone(), conditional)));
                if race && conditional {
                    assert!(
                        matches!(result, Err(DriveQuiltError::AlreadyExists { .. })),
                        "{result:?}"
                    );
                    assert_eq!(
                        store.objects.get(&key).map(Vec::as_slice),
                        Some(b"concurrent file".as_slice())
                    );
                } else {
                    result?;
                    assert_eq!(store.objects.get(&key).map(Vec::len), Some(size));
                }
                assert!(store.uploads.is_empty());
            }
        }
    }
    assert!(shared.lock().await.multipart_commits > 0);
    assert!(shared.lock().await.aborted > 0);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn native_copy_conditions_preserve_racing_target() -> TestResult {
    let (provider, shared, server) = fixture().await?;
    shared
        .lock()
        .await
        .objects
        .insert("source".to_owned(), b"source".to_vec());
    let source = ProviderPath::parse("source")?;
    for policy in [
        OverwritePolicy::Fail,
        OverwritePolicy::Skip,
        OverwritePolicy::Overwrite,
    ] {
        let key = format!("copy-{policy:?}");
        shared.lock().await.race = true;
        let result = provider
            .copy(&source, &ProviderPath::parse(&key)?, policy)
            .await;
        let store = shared.lock().await;
        if policy == OverwritePolicy::Overwrite {
            result?;
            assert_eq!(
                store.objects.get(&key).map(Vec::as_slice),
                Some(b"source".as_slice())
            );
        } else {
            assert!(matches!(result, Err(DriveQuiltError::AlreadyExists { .. })));
            assert_eq!(
                store.objects.get(&key).map(Vec::as_slice),
                Some(b"concurrent file".as_slice())
            );
        }
    }
    server.abort();
    Ok(())
}

#[tokio::test]
async fn multipart_conflicts_and_cleanup_failures_are_explicit() -> TestResult {
    for abort_failure in [false, true] {
        let (provider, shared, server) = fixture().await?;
        let path = ProviderPath::parse("conflicting-upload")?;
        let mut writer = provider.open_writer(&path, OverwritePolicy::Fail).await?;
        {
            let mut store = shared.lock().await;
            store.race = true;
            store.conflict = true;
            store.abort_failure = abort_failure;
        }
        for _ in 0..12 {
            writer
                .write_chunk(Bytes::from(vec![0x5a; 1024 * 1024]))
                .await?;
        }
        let result = writer.finish().await;
        assert!(result.is_err());
        if abort_failure {
            let error = result.err().ok_or("expected cleanup failure")?.to_string();
            assert!(
                error.contains("cleanup") && error.contains("commit"),
                "{error}"
            );
        }
        let store = shared.lock().await;
        assert_eq!(
            store.objects.get(path.as_str()).map(Vec::as_slice),
            Some(b"concurrent file".as_slice())
        );
        assert!(store.conditions.iter().all(|(_, conditional)| *conditional));
        assert_eq!(store.uploads.is_empty(), !abort_failure);
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn explicit_abort_cleans_only_owned_upload_and_existing_targets_are_preserved() -> TestResult
{
    let (provider, shared, server) = fixture().await?;
    let path = ProviderPath::parse("owned-upload")?;
    let mut writer = provider.open_writer(&path, OverwritePolicy::Fail).await?;
    for _ in 0..12 {
        writer
            .write_chunk(Bytes::from(vec![0x5a; 1024 * 1024]))
            .await?;
    }
    shared
        .lock()
        .await
        .objects
        .insert(path.as_str().to_owned(), b"concurrent file".to_vec());
    writer.abort().await?;
    for policy in [OverwritePolicy::Fail, OverwritePolicy::Skip] {
        let opened = provider.open_writer(&path, policy).await;
        match opened {
            Err(error) => assert!(
                matches!(error, DriveQuiltError::AlreadyExists { .. }),
                "{error}"
            ),
            Ok(writer) => {
                writer.abort().await?;
                return Err("existing destination writer unexpectedly opened".into());
            }
        }
        let copied = provider
            .copy(&ProviderPath::parse("missing-source")?, &path, policy)
            .await;
        if policy == OverwritePolicy::Skip {
            assert!(copied.is_ok());
        } else {
            assert!(matches!(copied, Err(DriveQuiltError::AlreadyExists { .. })));
        }
    }
    let store = shared.lock().await;
    assert!(store.uploads.is_empty());
    assert_eq!(store.conditions, [] as [(String, bool); 0]);
    assert_eq!(
        store.objects.get(path.as_str()).map(Vec::as_slice),
        Some(b"concurrent file".as_slice())
    );
    server.abort();
    Ok(())
}
