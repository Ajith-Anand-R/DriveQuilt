# Google Drive Setup Guide (BYO Desktop OAuth Client ID)

Alpha Nexus Phase 2 uses a **Bring Your Own Client ID** flow for development and personal use until a verified public Google OAuth application identity is approved (Phase 10).

## Step 1: Create a Google Cloud Project
1. Open [Google Cloud Console](https://console.cloud.google.com/).
2. Create a new project (e.g., `Alpha Nexus Dev`).
3. Navigate to **APIs & Services -> Library**, search for **Google Drive API**, and click **Enable**.
   - Do **not** enable Gmail API. Alpha Nexus never requests Gmail permissions.

## Step 2: Configure the OAuth Consent Screen
1. Open **APIs & Services -> OAuth consent screen**.
2. Choose **External** (or Internal for Workspace).
3. Enter App name (`Alpha Nexus`), user support email, and developer contact email.
4. Add your desired scope:
   - **Default (Recommended for testing):** `https://www.googleapis.com/auth/drive.file` — *sensitive*, NOT restricted; accesses only files/folders created or opened with Alpha Nexus.
   - **Full Access (Optional, explicit opt-in only):** `https://www.googleapis.com/auth/drive` — *restricted*; grants full read/write access across all Drive files.
5. Under **Test users**, add every Google account you plan to connect (up to 100 test users while in Testing status).

## Step 3: Create a Desktop App OAuth Client ID
1. Open **APIs & Services -> Credentials -> Create Credentials -> OAuth client ID**.
2. Application type: **Desktop app**.
3. Name: `Alpha Nexus Desktop`.
4. Copy the generated **Client ID** (and **Client Secret**, if displayed).
   - Never commit these values to Git or store them in `config.toml`.

## Step 4: Configure Alpha Nexus & Connect Multiple Accounts
```bash
# 1. Save your BYO Desktop OAuth client ID securely in your OS credential vault (interactive prompt)
alpha-nexus auth configure

# 2. Check OS keyring availability
alpha-nexus auth status

# 3. Register one or more independent Google Drive accounts
alpha-nexus provider add-gdrive personal --name "Google Personal"
alpha-nexus provider add-gdrive college --name "Google College"

#    Optional: full Drive access (explicit opt-in)
alpha-nexus provider add-gdrive work --name "Google Work" --scope drive

# 4. Sign in via your system default browser (OAuth2 PKCE S256 loopback flow)
alpha-nexus provider login personal
alpha-nexus provider login college

# 5. Inspect health, quota, and files
alpha-nexus provider list
alpha-nexus provider quota personal
alpha-nexus storage summary
alpha-nexus ls /personal/
alpha-nexus copy /personal/report.pdf /college/report.pdf
```

## Credential Storage & Revocation
- Tokens are stored exclusively inside your OS credential vault (`Windows Credential Manager`, `macOS Keychain`, or `Linux Secret Service`) under isolated per-account keys.
- `config.toml` stores **only** non-secret metadata and opaque `credential_ref` identifiers.
- Run `alpha-nexus provider logout <id>` to revoke tokens and remove vault entries (remote Drive files are never deleted).
- Run `alpha-nexus provider reconnect <id>` if a refresh token expires or is revoked.

## Known Limitations
- `drive.file` does **not** list pre-existing arbitrary files created outside Alpha Nexus.
- Google Workspace native files (Docs, Sheets, Slides) appear as `VirtualDocument` entries and cannot be raw-downloaded without export.
- Duplicate filenames within the same Drive folder cause explicit ambiguity errors rather than silently picking the wrong file.
- Cross-provider `move` remains deferred until Phase 4 durable journaling; use `copy` + verified `delete`.
