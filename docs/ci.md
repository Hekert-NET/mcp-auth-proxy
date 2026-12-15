# CI and release promotion

- Only a non-draft PR to develop triggers lightweight Rust unit tests and Clippy. No check on ordinary commits/pushes and no duplicate CI at test/main promotion.
- The owner-authorized deployment workflow builds the release image exactly once, tests credential isolation, full Compose startup and real browser save/delete behavior, and stores the tested image and compose bundle as an immutable artifact of that workflow run.
- The deployment job downloads only its own run artifact, verifies SHA256 and image version/revision labels, then sends it through HNetManager. No rebuild or secret-bearing build job. If tests fail, no deploy artifact is created and deployment is blocked.
- Browser regression uses actual built portal and browser-generated Origin, with synthetic session/credential API responses. Rust tests verify strict CSRF rejection and real PostgreSQL/OpenBao tests verify storage. Full real-user OAuth/browser integration remains a live test.
- Independent later deployment runs still rebuild once per run; cross-run and cross-environment artifact promotion is not yet implemented. Artifact retention is seven days. The prior release keeps running while the workflow verifies the new one.
- Older PR checks are canceled automatically. Existing deployment concurrency remains independent. If GitHub required checks are configured, align their names with the new checks job and path filtering.
