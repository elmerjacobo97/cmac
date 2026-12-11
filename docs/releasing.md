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
3. Update the Homebrew tap:
   ```sh
   scripts/update-formula.sh 0.2.0 ../homebrew-tap/Formula/cmac.rb
   cd ../homebrew-tap && git commit -am "cmac 0.2.0" && git push
   ```
   (clone `elmerjacobo97/homebrew-tap` next to this repo first). The formula installs the prebuilt binary.

Check: `brew upgrade cmac` and `curl -fsSL https://raw.githubusercontent.com/elmerjacobo97/cmac/main/install.sh | bash`
both end with `cmac --version` printing the new version.
