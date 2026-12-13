## Summary

<!-- What changed and why? -->

### ITIL change record

- **Change type:** <!-- Standard / Normal / Emergency -->
- **Service(s) affected:** <!-- nexus-api, nexus-sync, nexus-state, nexus-executor, nexus-safety -->
- **Risk and blast radius:** <!-- what can break, and for whom -->
- **Rollback:** <!-- Actions -> Rollback, or the exact revert path -->
- **Verification / evidence:** <!-- command or journey, environment, result link -->

See [`docs/operations/ITIL5_WORKING_FRAMEWORK.md`](docs/operations/ITIL5_WORKING_FRAMEWORK.md) §4.

### Feature -> dev promotion checklist

- [ ] Ordinary work branch targeting dev with feature implementation and tests verified.

## Security and Governance Checklist

- [ ] I assessed whether this change affects security posture, threat model, or governance controls.
- [ ] I verified no secrets, tokens, private keys, or sensitive internal data were introduced.
- [ ] I updated documentation/policies (`SECURITY.md`, `SUPPORT.md`, `CONTRIBUTING.md`, templates, workflows, `release.yml`) where required.
- [ ] If sensitive files changed, I requested and obtained required CODEOWNERS review.
- [ ] I linked the tracking issue (for example, `CON-176`).

## Sensitive Files (CODEOWNERS-enforced)

- `CODEOWNERS`
- `SECURITY.md`
- `SUPPORT.md`
- `docs/RELEASE.md`
- `CHANGELOG.md`
- `.github/ISSUE_TEMPLATE/**`
- `.github/PULL_REQUEST_TEMPLATE*`
- `.github/workflows/**`
- `.github/release.yml`

## Linked issue

Closes #
