# CPU Budget

- **Idle state:** `< 1%` CPU (event-driven timers and wakeups only; no busy polling!).
- **UI rendering:** Only redraw on state changes or active animations; coalesce transfer progress events to max 10 Hz per job.
- **Indexing & Hashing:** Run on lower-priority background worker threads with configurable concurrency cap so desktop foreground responsiveness never degrades.
- **Duplicate scans:** Filter by exact byte size in SQLite first — avoid CPU hashing or network downloads for unique-size files.
- **Battery awareness:** Pause optional background integrity verification when laptop power policies request throttling (future enhancement).
