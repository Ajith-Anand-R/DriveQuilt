# Core User Flows

1. **First Launch -> First Browse:** Welcome screen -> "Add Local Folder" (or "Connect Cloud") -> folder appears under `/accounts/` -> background index runs -> instant browse & search.
2. **Connect Google Account (Multi-Account):** Click "Add Account" -> choose Google Drive -> assign unique label (e.g., `google-work`) -> review requested scopes -> open system browser -> approve -> loopback callback confirms -> OS vault saves token -> quota displays shared Gmail/Photos/Drive notice.
3. **Copy / Move Between Providers:** Select file(s) -> Copy/Move -> choose target account or Intelligent Pool -> conflict check -> transfer queued -> progress & speed visible -> destination verified -> (move only) source deleted.
4. **Recover Failed Transfer:** Disconnect warning -> Transfers tab highlights failed/paused item -> clear reason (`Quota exceeded`, `Needs re-auth`, `Offline`) -> one-click fix/retry/resume.
5. **Export Secret-Free Config:** Settings -> Export Config -> displays explicit notice: *"Credentials, tokens, and encryption keys are excluded"* -> saves clean TOML/JSON.
