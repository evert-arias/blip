# Releasing `blip` (Rust, `v0.6.0+`)

> Releases up to `v0.5.4` were Python-based (archived on `archive/python`). Starting with `v0.6.0`, releases ship standalone Rust binaries on GitHub Releases and `maturin` binary wheels on PyPI (`blip-speedtest`). All package registries standardize on **`blip-speedtest`** (while the installed CLI binary remains **`blip`**).

1. **Bump the version** in all three manifests:
   - `Cargo.toml` (`version = "X.Y.Z"`)
   - `pyproject.toml` (`version = "X.Y.Z"`)
   - `npm/blip/package.json` (`"version": "X.Y.Z"`, plus `optionalDependencies` or let CI stage them)
2. **Verify locally:**
   ```bash
   cargo test
   cargo clippy --all-targets -- -D warnings
   cargo build --release
   ./target/release/blip --doctor --offline --no-color
   ./target/release/blip --json --no-save
   bash -n install.sh && ./install.sh --dry-run
   bash -n packaging/npm/stage_packages.sh
   bash -n packaging/homebrew/render_formula.sh
   ```
3. **Commit and tag:**
   ```bash
   git add -A
   git commit -m "chore: release vX.Y.Z"
   git tag vX.Y.Z
   git push origin main vX.Y.Z
   ```
4. **GitHub Actions (`release.yml`):**
   - Verifies the tag matches `Cargo.toml`, `pyproject.toml`, and `npm/blip/package.json`.
   - Builds `blip-macos-arm64`, `blip-macos-x86_64`, `blip-linux-x86_64`, and `blip-linux-aarch64`.
   - Generates `SHA256SUMS` and `blip-speedtest.rb` (Homebrew formula), attaches `install.sh`, and publishes the GitHub Release (marking `-rc` / `-beta` tags as prereleases).
   - On stable tags (no `-` suffix):
     - **PyPI (`publish-pypi`):** Builds `maturin` binary wheels for all four targets plus an `sdist`, and publishes `blip-speedtest` via Trusted Publishing (`pypi` GitHub environment).
     - **crates.io (`publish-crates`):** Runs `cargo publish --locked` when `CARGO_REGISTRY_TOKEN` is set.
     - **npm (`publish-npm`):** Stages `@picogeeks/blip-speedtest` + the four platform packages (`@picogeeks/blip-speedtest-{darwin-arm64,darwin-x64,linux-x64,linux-arm64}`) via `packaging/npm/stage_packages.sh`, and publishes them with `--access public` when `NPM_TOKEN` is set.
     - **Homebrew tap (`update-homebrew-tap`):** Commits `Formula/blip-speedtest.rb` to `picogeeks/homebrew-tap` when `HOMEBREW_TAP_TOKEN` is set.

## One-time registry setup (GitHub Actions secrets)

| Channel | Secret / Setup | Notes |
| :--- | :--- | :--- |
| **PyPI** | Trusted Publishing (`pypi` environment) | Already configured for `blip-speedtest` |
| **crates.io** | `CARGO_REGISTRY_TOKEN` | Create an API token at `crates.io/settings/tokens` with `publish-new` + `publish-update` scope |
| **npm** | `NPM_TOKEN` | Create a Granular Access Token on `npmjs.com` under `picogeeks` with Read & Write for `@picogeeks/blip-speedtest` and `@picogeeks/blip-speedtest-{darwin,linux}-{arm64,x64}` |
| **Homebrew** | `HOMEBREW_TAP_TOKEN` | Create the `picogeeks/homebrew-tap` repo and add a fine-grained PAT with `Contents: Read and write` on that repo |

> Jobs whose secret is not yet configured skip cleanly without failing the release. Before the first publish, verify availability with `cargo search blip-speedtest` and `npm view @picogeeks/blip-speedtest`.
