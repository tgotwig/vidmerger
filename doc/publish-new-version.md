# publish-new-version

## 🎉 New version

1. Rename the old version everywhere to the new one, except for the changelog. Update `Cargo.lock` with `cargo update -p vidmerger`, because crates.io publishes with `--locked`.
2. Update [README.md](../README.md) with changes from the [CHANGELOG.md](../CHANGELOG.md).
3. Have `Unreleased` still in the changelog.
4. Create a commit `ci: publish x.y.z` from that, but dont push it.
5. Push a version tag in the format `x.y.z`.
6. If everything looks good, remove the draft marker of the release.
7. Merge the PRs in [homebrew-vidmerger](https://github.com/tgotwig/homebrew-vidmerger) and [homebrew-linux-vidmerger](https://github.com/tgotwig/homebrew-linux-vidmerger).
8. Merge the commit into the `main` branch.

## 🔁 Existing version again

For example to publish an existing version on a new channel, or after a job failed. The builds run again, but every step that publishes something skips it when it is already done.

1. A manual run builds from `main` on GitHub. Fetch it and the tag from GitHub, so stale local refs can't hide a difference: `git fetch https://github.com/tgotwig/vidmerger.git +main:refs/check/main +refs/tags/x.y.z:refs/check/x.y.z`
2. Check that `main` has the version `x.y.z`: `git show refs/check/main:Cargo.toml | grep '^version'`
3. Check that `main` has the same build inputs as the tag: `git diff refs/check/x.y.z refs/check/main -- src Cargo.lock Cargo.toml .tool-versions` may only show packaging metadata like `[package.metadata.deb]`. Prepare only stops a run when the version differs, so this check is up to you.
4. Start the release by hand: `gh workflow run release.yaml -R tgotwig/vidmerger -f tag=x.y.z`. It prints the URL of the run, which ends with the run ID.
5. Follow it with `gh run watch <RUN_ID> -R tgotwig/vidmerger --exit-status`. Only go on when the run succeeded. If it failed, fix the cause and start again at step 1.
6. If the release is still a draft, check that all files are attached (`gh release view x.y.z -R tgotwig/vidmerger`), then remove the draft marker.
7. If the run opened new PRs in [homebrew-vidmerger](https://github.com/tgotwig/homebrew-vidmerger) or [homebrew-linux-vidmerger](https://github.com/tgotwig/homebrew-linux-vidmerger), merge them.
8. Run [install.yaml](../.github/workflows/install.yaml) by hand: `gh workflow run install.yaml -R tgotwig/vidmerger`
