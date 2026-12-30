# SMB Provider Design (Phase 8)

## Integration Strategy
OpenDAL `0.60.0` does **not** include a built-in `services-smb` feature. Two approaches will be evaluated at the start of Phase 8:
1. **OS-Mounted Share via `services-fs`:** Works immediately for mapped/mounted Windows UNC (`\\server\share`) and Linux/macOS SMB mounts with zero native protocol parser risk.
2. **Pure/Native SMB2/3 Rust Adapter:** Evaluate maturity, security, and license of maintained crates (e.g., `smb`) only if direct credential-managed mounting without OS mapping is demanded.

## Security Notes
- Prefer SMB 3.x with encryption enabled; warn on legacy SMB 1/2 if detected.
- Credentials stored exclusively in OS vault.
