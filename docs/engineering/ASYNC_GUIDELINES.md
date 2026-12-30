# Async & Tokio Guidelines (Local Skill Replacement)

## Non-Blocking Rules
- Never call synchronous filesystem I/O, SQLite queries, `std::thread::sleep`, or CPU-heavy hashing (`BLAKE3` on large buffers / `Argon2id`) directly on async worker threads.
- Dispatch blocking work via `tokio::task::spawn_blocking` (or a dedicated bounded worker pool for SQLite writes to eliminate lock contention).
- Never hold a `std::sync::Mutex` guard across an `.await` point.

## Backpressure & Bounded Queues
- Use bounded `tokio::sync::mpsc::channel(capacity)` — never `unbounded_channel` for transfer chunks, directory scan events, or UI progress streams.
- Coalesce high-frequency progress updates (e.g., max 10 Hz per job) so the UI thread never floods.

## Cancellation & Timeouts
- Wrap all network calls with explicit connect, read, and total timeouts.
- Propagate `CancellationToken` into transfer loops so user cancels release sockets, temp files, and concurrency permits promptly.
- Ensure every `select!` branch documents cancellation safety.

## Concurrency Control
- Gate concurrency with `Semaphore` permits at two levels: global transfer limit + per-account limit.
- Guard OAuth token refreshes with a single-flight per-account async mutex.
