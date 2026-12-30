# Failure Recovery Tests

Fault-injection scenarios automated via `drivequilt_testkit` mock provider wrappers:

1. **Mid-transfer disconnect** at 10%, 50%, and 99% -> resume or safe retry without data loss.
2. **Process kill simulation** leaving `running` / `verifying` journal rows -> startup reconciles cleanly.
3. **Destination checksum mismatch** on `move` -> source MUST remain intact; invalid temp file removed.
4. **Disk full / quota exceeded** mid-write -> job pauses cleanly; no silent truncation.
5. **Expired OAuth token** under 8 concurrent transfers -> single-flight refresh executes once; all succeed or pause together.
6. **Corrupted SQLite DB** simulation -> quarantined safely; rebuild from remote succeeds.
7. **Removable drive unplugged mid-scan** -> transitions to `Offline` without crashing app or deleting catalog.
