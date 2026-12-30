# CI and releases

Every change goes through a pull request: own branch → `develop` → `test` → `main`. Versions are tags `vX.Y.Z`. Nothing is rebuilt between the steps except the release images that `uitrollen.yml` builds once for test.

| Step | Trigger | What runs |
|---|---|---|
| Pull request to `develop` | PR to `develop` | `controleren.yml`: no tests, except for Dependabot pull requests. Dependabot pull requests that fix a serious vulnerability are handled by `dependabot-urgent.yml`. |
| Tests | PR to `test` | `controleren.yml`: jobs `rust` (Rust tests, Clippy, Clockify tool fixture), `stack` (Docker build, Compose stack, Clockify OAuth, existing realm and browser tests) and `tests`, which collects both. |
| Check to `main` | PR from `test` to `main` | `controleren.yml` job `geteste-versie`: checks that the content is exactly the content of `test`, and that the `tests` check passed for it. |
| Version | Push to `main` | `versie.yml`: turns the release candidate of that content into version `vX.Y.Z`. A label `minor` or `major` on the pull request to `test` sets the number; without a label the last number goes up. |
| Release | Manual, through HNetManager | `uitrollen.yml`. The test environment builds the images, delivers them to the test server and stores them as release candidate `vX.Y.Z-rc.N`. Production delivers exactly those images, never a new build. |
| Credential isolation | PR to `develop` | `clockify-fixture.yml`: real disposable tests on GitHub-hosted runners. |

- This repository is public, so every job uses a GitHub-hosted runner; our own runners do not serve public repositories. Pull requests from forks do not start the checks: every job that runs on `pull_request` checks `github.event.pull_request.head.repo.full_name == github.repository`.
- Dependabot pull requests run the tests on `develop`; `dependabot-urgent.yml` merges a serious security fix into `develop` and, when `develop` contains nothing else, into `test`.
- Browser tests exercise the real portal, Keycloak and browser Origin. Real Clockify and real ChatGPT remain a live test after deploy.
