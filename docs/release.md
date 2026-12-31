# Releasing Lanhawk

A release is one NSIS installer plus `latest.json`, both attached to a GitHub release. Installed copies read `latest.json` from the newest release, download the installer, and the helper installs it without a UAC prompt.

## v0.1.0

The first release went out before the steps below were done, in a private repository. It was built with `pnpm build`, is unsigned, and has no `latest.json`. Its copies have no update key, so they can never update themselves: the next version has to be installed by hand over them.

## Once, before the first public release

1. **Update key.** Create it and keep the private half offline, with a backup. Losing it means installed copies can never update again; leaking it lets someone else ship updates to every user.

   ```powershell
   pnpm tauri signer generate -w "$HOME\lanhawk-update.key"
   ```

   Copy the content of `lanhawk-update.key.pub` into `crates/lanhawk-core/update-key.pub` and commit that file. While it is empty, the app shows no update controls and the helper refuses every update.

2. **Code-signing certificate.** Without one, SmartScreen warns about the installer. Set `bundle.windows.certificateThumbprint` or `bundle.windows.signCommand` in `crates/lanhawk-app/tauri.conf.json`. Sign `lanhawk-helper.exe` as well: `tauri build` bundles it as a resource and does not sign it.

3. **Speed test terms.** Confirm that Cloudflare's terms allow its speed test endpoints in a distributed app (see the README), or switch the default server.

4. **Public repository.** The app fetches `latest.json` and the installer without signing in, so updates only work once the repository is public.

## Each release

1. Set the new version in `Cargo.toml` (`[workspace.package]`), `crates/lanhawk-app/tauri.conf.json` and `ui/package.json`. Use `major.minor.patch` only; the helper refuses anything else, and anything not newer than what is installed. Add a `## <version>` section to `CHANGELOG.md`; `scripts/release.mjs` copies it (capped at 4096 characters) into `latest.json` as plain-text `notes`.
2. Check that CI is green on the commit (`.github/workflows/`), or run its checks locally (see the README).
3. Build and sign (keeping the private key offline on your machine — never commit it or upload it to CI secrets):

   ```powershell
   $env:TAURI_SIGNING_PRIVATE_KEY_PATH = "$HOME\lanhawk-update.key"
   pnpm release
   ```

4. Test the installer on a clean Windows 11 machine, and as an update over the previous release.
5. Create a **draft** GitHub release `v<version>`, upload `Lanhawk_<version>_x64-setup.exe` first and `latest.json` second from `target\release\bundle\nsis\`, then publish the release. Publishing atomically after both assets are uploaded prevents clients from seeing `latest.json` with a missing installer. It must be a full release: GitHub's `latest` link skips drafts and pre-releases.

## What protects an update

- The app only finds and downloads the installer. The helper, which runs as LocalSystem, trusts none of that.
- The helper reads the file into memory, checks its signature against the key compiled into the helper, and writes those same bytes to a folder only SYSTEM and administrators can write to before running them.
- The version comes from the signed comment in the signature, not from `latest.json`, so an old installer cannot be offered as a new one. Keep the file name `Lanhawk_<version>_x64-setup.exe`.
- The installer stops and replaces the helper. The new helper then reopens the app in the user's session.
