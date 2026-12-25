# CI and release promotion

Build once on Develop, test that exact image on Test, deploy that exact image from Main. Nothing is rebuilt after Develop.

| Step | Trigger | What runs |
|---|---|---|
| PR checks | Non-draft PR to `develop` | `ci.yml`, two jobs at the same time: Rust tests + Clippy + Clockify tool fixture; and one image build followed by the full Compose stack with Clockify OAuth, existing realm and the browser flow. Also the credential isolation fixture (`clockify-fixture.yml`). |
| Develop build | Push to `develop` (or manual dispatch) | `release-develop.yml`: fingerprint regression, Rust tests + Clippy, Clockify tool fixture, credential isolation against real PostgreSQL/OpenBao, then builds the image **once** and stores it as artifact `candidate-<fingerprint>` (image, compose bundle, `release.json`, SHA256SUMS; 30 days). |
| Test verification | Push to `test` (or manual dispatch) | `promote-test.yml`: fetches that candidate (no rebuild), verifies checksums, image ID, fingerprint label and compose bytes, then runs the full Compose stack with Clockify automatic OAuth, the existing-realm upgrade and the Chromium browser/OAuth flow. Records the passing candidate as `tested-<fingerprint>`. |
| Deploy | `.hnet-deploy-request` change on `main`, or HNetManager dispatch | `deploy-production.yml`: on `main`/`test` only the candidate that passed Test verification is accepted; on `develop` the built candidate. Verifies provenance (workflow, branch, owner, ancestry, artifact/run IDs), checksums, image ID and compose bytes, adds only the HNetManager version label (layers asserted identical) and delivers via HNetManager. No Rust/React build, no test re-run. |

- The source fingerprint hashes the whole tracked tree except `.hnet-deploy-request`. Merge commit IDs differ between branches, but develop, test and main must contain identical content; a hotfix committed directly on `test` or `main` therefore cannot be deployed until it went through develop.
- Builds keep Caddy and the Rust dependencies in the GitHub Actions cache; pull requests can read what Develop stored, not the other way round. The final stage of the Develop build is never cached, so it always gets current Debian packages.
- Waiting and failing: a promotion or deploy started while its upstream run is still running waits for it (up to 30 minutes). If the newest relevant upstream run failed, or the newest successful one built different source, it fails immediately with the run ID instead of using an older image. If an artifact expired (30 days), re-run the Develop build and then Test verification via workflow dispatch on those branches.
- Normal routine: feature/hotfix PR to develop (checks) → merge → develop build → PR develop→test → merge → Test verification → PR test→main → merge → request deploy. Only re-test when there are findings: a new change restarts at develop.
- Release workflows run only for this repository and owner KevinHekert, on push/dispatch (never PR artifacts). Build and test jobs have no deployment secrets. Protect branch writes, workflow changes and environments.
- Browser tests exercise the real portal, Keycloak and browser Origin. Real Clockify and real ChatGPT remain a live test after deploy.
