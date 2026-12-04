# publish-new-version

## 🎉 New version

1. Rename the old version everywhere to the new one, except for the changelog. Update `Cargo.lock` with `cargo update -p vidmerger --offline`, because crates.io publishes with `--locked`.
2. Update [README.md](../README.md) with changes from the [CHANGELOG.md](../CHANGELOG.md).
3. Have `Unreleased` still in the changelog.
4. Create a commit `ci: publish x.y.z` from that, but dont push it.
5. Push a version tag in the format `x.y.z`.
6. If everything looks good, remove the draft marker of the release.
7. Merge the PRs in [homebrew-vidmerger](https://github.com/tgotwig/homebrew-vidmerger) and [homebrew-linux-vidmerger](https://github.com/tgotwig/homebrew-linux-vidmerger).
8. Merge the commit into the `main` branch.

## 🔁 Existing version again

For example to publish an existing version on a new channel, or after a job failed. Every job skips what is already done.

1. Make sure `main` has the version `x.y.z` in `Cargo.toml` and the same tool code as the tag (`git diff x.y.z main -- src`), because a manual run builds from `main`. Otherwise Prepare stops the run.
2. Start the release by hand: `gh workflow run release.yaml -R tgotwig/vidmerger -f tag=x.y.z`
3. Follow it with `gh run watch -R tgotwig/vidmerger`.
4. If the release is still a draft, remove the draft marker.
5. If the run opened new PRs in [homebrew-vidmerger](https://github.com/tgotwig/homebrew-vidmerger) or [homebrew-linux-vidmerger](https://github.com/tgotwig/homebrew-linux-vidmerger), merge them.
6. Run [install.yaml](../.github/workflows/install.yaml) by hand: `gh workflow run install.yaml -R tgotwig/vidmerger`
