//! Reusable network reliability policy: timeouts, retries, jittered backoff,
//! `Retry-After` handling, and per-provider concurrency limiting.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use drivequilt_core::{DriveQuiltError, DriveQuiltResult};
use rand::RngExt;
use reqwest::StatusCode;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

/// Classification of an HTTP or transport failure for retry decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    /// Transient server/network error safe to retry with backoff.
    Transient,
    /// Explicit server rate limit (`429` / `503`) with optional `Retry-After` hint.
    RateLimited {
        /// Server-requested delay before next attempt.
        retry_after: Option<Duration>,
    },
    /// Access token expired (`401`); trigger single-flight refresh once.
    AuthExpired,
    /// Permanent auth or permission failure (`403` non-rate-limit, `invalid_grant`).
    AuthPermanent,
    /// Non-retryable client or semantic error (`400`, `404`, `409`, etc.).
    Permanent,
}

/// Configurable network timeout, retry, backoff, and concurrency policy.
#[derive(Debug, Clone)]
pub struct NetworkPolicy {
    /// TCP/TLS connect timeout.
    pub connect_timeout: Duration,
    /// Per-request total timeout (avoid setting too short for large streaming bodies).
    pub request_timeout: Duration,
    /// Maximum retry attempts after the initial try (`0` disables retries).
    pub max_retries: u32,
    /// Base delay for exponential backoff.
    pub base_backoff: Duration,
    /// Upper bound on backoff delay.
    pub max_backoff: Duration,
    /// Maximum concurrent in-flight HTTP requests per provider instance.
    pub max_concurrency: usize,
}

impl Default for NetworkPolicy {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(15),
            request_timeout: Duration::from_secs(60),
            max_retries: 3,
            base_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(30),
            max_concurrency: 4,
        }
    }
}

impl NetworkPolicy {
    /// Builds a hardened `reqwest::Client` using `rustls` and configured connect timeout.
    pub fn build_http_client(&self) -> DriveQuiltResult<reqwest::Client> {
        reqwest::Client::builder()
            .connect_timeout(self.connect_timeout)
            .pool_max_idle_per_host(self.max_concurrency.max(2))
            .user_agent(concat!("DriveQuilt/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| DriveQuiltError::Internal(format!("failed to build HTTP client: {e}")))
    }

    /// Creates a bounded concurrency limiter matching `max_concurrency`.
    #[must_use]
    pub fn concurrency_limiter(&self) -> Arc<Semaphore> {
        Arc::new(Semaphore::new(self.max_concurrency.max(1)))
    }

    /// Computes jittered exponential backoff for `attempt` (`0`-indexed retry).
    #[must_use]
    pub fn backoff_delay(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        if let Some(hint) = retry_after {
            return hint.min(self.max_backoff);
        }
        let mult = 1u32.checked_shl(attempt.min(16)).unwrap_or(u32::MAX);
        let raw = self.base_backoff.saturating_mul(mult).min(self.max_backoff);
        let jitter_pct: f64 = rand::rng().random_range(0.5..=1.0);
        Duration::from_secs_f64(raw.as_secs_f64() * jitter_pct)
    }
}

/// Parses an integer `Retry-After` HTTP header value (in seconds).
#[must_use]
pub fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let val = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let secs: u64 = val.trim().parse().ok()?;
    Some(Duration::from_secs(secs))
}

/// Classifies an HTTP response status (and optional `Retry-After` header).
#[must_use]
pub fn classify_http_status(
    status: StatusCode,
    headers: &reqwest::header::HeaderMap,
) -> FailureClass {
    match status {
        StatusCode::UNAUTHORIZED => FailureClass::AuthExpired,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
            FailureClass::RateLimited {
                retry_after: parse_retry_after(headers),
            }
        }
        StatusCode::REQUEST_TIMEOUT
        | StatusCode::BAD_GATEWAY
        | StatusCode::GATEWAY_TIMEOUT
        | StatusCode::INTERNAL_SERVER_ERROR => FailureClass::Transient,
        StatusCode::FORBIDDEN => FailureClass::AuthPermanent,
        _ => FailureClass::Permanent,
    }
}

/// Executes an **idempotent** async HTTP operation with bounded jittered retries and cancellation.
///
/// Non-idempotent requests (such as file creation without idempotency keys) must pass
/// `idempotent = false` so they never silently duplicate remote artifacts.
pub async fn execute_with_retry<T, F, Fut>(
    policy: &NetworkPolicy,
    limiter: &Semaphore,
    cancel: &CancellationToken,
    idempotent: bool,
    mut op: F,
) -> Result<T, (FailureClass, DriveQuiltError)>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, (FailureClass, DriveQuiltError)>>,
{
    let _permit = limiter.acquire().await.map_err(|_| {
        (
            FailureClass::Permanent,
            DriveQuiltError::Internal("rate limiter closed".to_owned()),
        )
    })?;

    let mut attempt: u32 = 0;
    loop {
        if cancel.is_cancelled() {
            return Err((
                FailureClass::Permanent,
                DriveQuiltError::TransferCancelled {
                    bytes_transferred: 0,
                },
            ));
        }

        match op().await {
            Ok(val) => return Ok(val),
            Err((class, err)) => {
                let retry_after = match class {
                    FailureClass::RateLimited { retry_after } => retry_after,
                    FailureClass::Transient => None,
                    FailureClass::AuthExpired
                    | FailureClass::AuthPermanent
                    | FailureClass::Permanent => return Err((class, err)),
                };
                if !idempotent || attempt >= policy.max_retries {
                    return Err((class, err));
                }
                let delay = policy.backoff_delay(attempt, retry_after);
                attempt = attempt.saturating_add(1);
                tokio::select! {
                    () = cancel.cancelled() => {
                        return Err((
                            FailureClass::Permanent,
                            DriveQuiltError::TransferCancelled { bytes_transferred: 0 },
                        ));
                    }
                    () = tokio::time::sleep(delay) => {}
                }
            }
        }
    }
}
