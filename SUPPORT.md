# Conxian Nexus Support Guidance

Conxian Nexus is non-custodial, sovereign proof infrastructure operating on a fail-closed model. Public support is community best-effort under the repository licence. There is **no guaranteed response or resolution SLA** for public issues.

The targets below are non-binding maintainer guidelines. Commercial response commitments exist only under a signed B2B agreement.

## Support Tiers & Non-Binding Targets

| Severity Level | Definition | Target Acknowledgment | Target Resolution | Escalation Channel |
|---|---|---|---|---|
| **L3 - Critical** | Downtime, attestation failure, or potential vulnerability. | 3 business days | Best effort; target advisory within 10 business days. | Email [security@conxian-labs.com](mailto:security@conxian-labs.com) or PGP dispatch. |
| **L2 - Major** | Adapter sync drift > 2 blocks, Safety Mode, or SRL-1 blocks. | 5 business days | Best effort; target within 20 business days. | Open a Technical Issue on GitHub; routed to `@Conxian/security-team`. |
| **L1 - Minor** | Local config, docs ambiguity, non-critical CLI/telemetry. | 10 business days | Roadmap dependent; no fixed date. | Open a General Issue on GitHub; routed to community maintainers. |

## Where to Get Help

- **General Support & Configuration:** Open a GitHub issue using the appropriate template.
- **Protocol or Workflow Bugs:** Submit a GitHub issue using the Bug Report template.
- **Governance or Policy Requests:** Submit a GitHub issue using the Governance Request template.
- **Operational Inquiries:** Email [support@conxian-labs.com](mailto:support@conxian-labs.com).

## Security Vulnerabilities

Do **not** report vulnerabilities in public GitHub issues.

Follow the private vulnerability reporting procedure detailed in [SECURITY.md](./SECURITY.md) (GitHub private advisories or direct email to `security@conxian-labs.com`).
