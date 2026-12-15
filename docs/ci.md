# CI and release promotion

- Feature pushes: Rust unit tests and Clippy only.
- PR to develop: full build, Rust tests and actual PostgreSQL/OpenBao credential isolation.
- PR to test: build and full Compose smoke test. Wait for the develop gate before promotion.
- Main: no duplicate Rust CI. The existing HNetManager deployment workflow independently verifies and deploys an explicitly requested release.
- Superseded runs within the same branch/PR are canceled; the deployment workflow has separate concurrency and is not canceled by CI.
- Documentation-only and CI-configuration-only changes do not start application builds. Check workflow syntax separately when modifying CI. If required checks are configured in GitHub, align their names and skip behavior with these path filters.
- This change does not alter HNetManager deployment or the current running release. The deployment still performs its own build and verification; cross-stage immutable image promotion is a separate optimization.
