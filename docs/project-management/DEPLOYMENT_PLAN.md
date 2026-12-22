# Deployment Plan — AeroWall v1.0.0

**Release Target:** `v1.0.0` (Windows 10 21H2+ & Windows 11 22H2–24H2+ x64)  
**Security Posture:** Per-User installation (`{localappdata}\Programs\AeroWall`), zero UAC elevation (`NFR-SEC-01`).

---

## 1. Pre-Release Checklist

- [x] Workspace version bumped cleanly to `1.0.0` in `Cargo.toml` (inherited by all 4 crates).
- [x] `cargo fmt --all -- --check` — 0 diffs.
- [x] `cargo check --workspace --all-targets` — 0 errors.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` — 0 warnings.
- [x] `cargo test --workspace` — 65/65 passing, 0 failed.
- [x] `QA_VERIFICATION_REPORT.md` signed off (`TD-01` Resolved, 0 security audit findings).
- [x] `dist/` excluded in `.gitignore` (zero release binaries committed to Git).
- [x] Production staging smoke test passed from unpacked portable ZIP (`engine_version = 1.0.0`, `EXIT_CODE=0`, `STRAY_PROCESSES=0`).

---

## 2. Reproducible Build & Packaging Procedure

1. Run the release builder from the repository root:
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
   ```
2. Verify generated outputs in `dist/`:
   - `dist/AeroWall-v1.0.0-win64-portable.zip`
   - `dist/SHA256SUMS.txt`
   - `dist/AeroWall-v1.0.0-win64-setup.exe` (compiled automatically if Inno Setup 6 `ISCC.exe` is installed; otherwise install Inno Setup 6 and run `"C:\Program Files (x86)\Inno Setup 6\ISCC.exe" packaging\aerowall.iss`).
3. Verify SHA-256 integrity:
   ```powershell
   Get-FileHash .\dist\AeroWall-v1.0.0-win64-portable.zip -Algorithm SHA256
   ```

---

## 3. Post-Merge GitHub Release & Git Tagging (`v1.0.0`)

After the Project Owner merges `release/task-5-3-v1-0-0-packaging` into `main`, run:

```powershell
git checkout main
git pull --ff-only origin main
git tag -a v1.0.0 -m "Release AeroWall v1.0.0"
git push origin v1.0.0
```

Then create a GitHub Release for tag `v1.0.0` pasting `docs/RELEASE_NOTES_v1.0.0.md` and attaching:
- `AeroWall-v1.0.0-win64-portable.zip`
- `SHA256SUMS.txt`
- `AeroWall-v1.0.0-win64-setup.exe` (when built with Inno Setup 6)

---

## 4. Rollback & Clean Uninstall Procedure

### Rollback
- Delete or mark the GitHub Release as pre-release/yanked, and restore the prior release tag binaries.
- SQLite `aerowall.db` uses additive versioned migrations (`schema_migrations`), and `.awpreset` files carry `schema_version = 1`.

### Clean End-User Uninstall
1. Quit AeroWall from the System Tray (**Quit AeroWall**) — restores the user's prior static Windows wallpaper and removes the tray icon.
2. Run **Uninstall AeroWall** (Inno Setup removes `{localappdata}\Programs\AeroWall`, Start Menu shortcuts, and `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\AeroWall`), or delete the portable folder.
3. Optionally remove `%LOCALAPPDATA%\AeroWall` to delete `aerowall.db` and `logs\`.
