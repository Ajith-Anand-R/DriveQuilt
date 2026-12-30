# Offline Architecture

## Core Capability
Users can browse folder trees, inspect sizes/modified timestamps, run global searches, check duplicate candidates (from previously indexed hashes), and queue transfers **without internet access or plugged-in external drives**.

## Offline States

- **Removable Drive Disconnected:** Matched by `volume_uuid` / OS disk identifier rather than fragile drive letters (`E:` vs `F:`). Shows `Offline — reconnect "<label>"` badge.
- **Network Outage / Cloud Unreachable:** Accounts transition to `Offline` after bounded timeout; UI remains fully responsive and browsable from SQLite catalog.
- **Offline Queuing:** Users can enqueue copy/backup jobs targeting offline destinations; jobs enter `waiting_for_account` and automatically resume when the account returns online (if user enabled auto-resume).
- **Read-Only Graceful Degradation:** Operations requiring live bytes (streaming, opening uncached file, verifying hash) clearly explain offline status and never hang indefinitely waiting on sockets.
