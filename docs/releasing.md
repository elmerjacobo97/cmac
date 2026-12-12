# Releasing

1. Bump `version` in the root `Cargo.toml` (workspace package). The `cmac-*` dependencies in `crates/*/Cargo.toml`
   carry a version too: set it to the new one (required when the minor or major number changes, or the build fails).
   Then run `cargo build` so `Cargo.lock` updates and `cargo test --workspace --locked`; commit only if both pass.
2. Tag and push:
   ```sh
   git tag v0.2.0 && git push origin main v0.2.0
   ```
   `.github/workflows/release.yml` checks that the tag matches the version, runs the tests, builds
   `aarch64-apple-darwin` and `x86_64-apple-darwin`, and publishes `cmac-<target>.tar.gz` plus `SHA256SUMS`
   to a GitHub release. Asset names carry no version, so `install.sh` can use `releases/latest/download/`.
3. The release workflow updates Homebrew after publishing the release. It renders
   `homebrew-tap/Formula/cmac.rb` from the release `SHA256SUMS`, then commits and pushes it
   to `elmerjacobo97/homebrew-tap` if it changed. The formula installs the prebuilt binary.

   One-time GitHub setup: create a fine-grained personal access token for only the
   `homebrew-tap` repository, grant **Contents: Read and write**, then save it in this
   repository as **Settings → Secrets and variables → Actions → `HOMEBREW_TAP_TOKEN`**.
   The release job uses that token only to check out and push the tap. If the secret is
   missing, the release still succeeds and the Homebrew sync step emits a warning and
   skips the formula update. Rotating the token requires updating this repository secret.

4. After the release completes, run `brew update && brew upgrade cmac`, then verify with
   `cmac --version`. The curl installer follows GitHub's latest release directly; verify
   that installation with the same command.

For a release smoke check, install through each method and confirm `cmac --version` prints
the published version.
