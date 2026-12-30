# Google OAuth Verification Plan (Public Release — Phase 10)

Alpha Nexus currently supports **Bring Your Own Client ID** mode for development and personal testing. Publishing a built-in official Alpha Nexus Google OAuth identity to general users requires completing Google's OAuth verification process.

## Scope Classification Comparison

| Scope | Google Tier | User Access | Verification Requirements |
| --- | --- | --- | --- |
| `https://www.googleapis.com/auth/drive.file` | **Sensitive** (NOT restricted) | Files/folders created or explicitly selected with Alpha Nexus | Basic brand + sensitive-scope verification, hosted Privacy Policy & Terms, authorized domain, demo video, justification. **No mandatory CASA third-party audit.** |
| `https://www.googleapis.com/auth/drive` | **Restricted** | Full read/write access to all Drive files | Full restricted-scope review, Limited Use compliance declaration, demo video, plus potential annual third-party security assessment (**CASA/RAMP**) depending on architecture/data handling. |

## Recommended Rollout Strategy
1. **Phase 2–9 (Development / Alpha):** Keep **BYO Desktop Client ID** mode + `drive.file` default (`drive` explicit opt-in).
2. **Phase 10 (Public Beta):**
   - Submit **sensitive** verification for `drive.file` first (faster, zero mandatory CASA cost) with an official desktop client identity.
   - Continue supporting optional **BYO Client ID** for power users who want unrestricted `drive` access while restricted-scope review is evaluated.
   - Host public HTTPS Privacy Policy (with Google API Services User Data Policy **Limited Use** disclosure) and Terms on an owner-verified domain.

## Pre-Submission Checklist
- [ ] Authorized HTTPS domain verified in Google Cloud Console Search Console.
- [ ] Privacy Policy URL live (explicitly discloses local-only storage, zero Alpha Innovations servers, Limited Use compliance, and token revocation instructions).
- [ ] Terms of Service URL live.
- [ ] Unlisted YouTube demo video showing real desktop browser OAuth consent screen, `drive.file` usage, and multi-account management.
- [ ] Exact written scope justification explaining why Alpha Nexus requests no Gmail/Contacts/Photos scopes.
- [ ] Clear confirmation that Alpha Nexus never stores user tokens or files on any central server.
