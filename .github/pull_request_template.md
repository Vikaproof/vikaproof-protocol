<!-- Base branch: `develop`. Only release PRs (develop -> main) target `main`. -->

## Summary

<!-- What does this PR change, and why? One topic per PR. -->

## Spec section

<!-- Which section(s) of docs/spec.md does this implement or change? e.g. "Project Escrow > Functions: fund" -->

## Tests added

<!-- List the tests. Cover the happy path, every error code, wrong-state calls and unauthorized callers. -->

## Checklist

- [ ] Base branch is `develop` (only release PRs from `develop` target `main`)
- [ ] Branch name follows `feat/…`, `fix/…` or `chore/…`
- [ ] Commits follow Conventional Commits
- [ ] `just lint` passes (fmt + clippy, no warnings)
- [ ] `just test` passes
- [ ] `just build` passes
- [ ] Tests added for every new behaviour
- [ ] `docs/spec.md` updated if behaviour changed (and listed under "Changes since …")
- [ ] No `unwrap()` / `expect()` on anything a caller controls
- [ ] `CHANGELOG.md` updated under Unreleased
