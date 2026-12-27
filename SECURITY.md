# Security Policy

## No Secrets / Local-First Policy
- This repository contains **no embedded API keys, access tokens, private credentials, or telemetry endpoints**.
- Local MCP/automation servers bind to loopback (`127.0.0.1`) only and require explicit user opt-in.

## Reporting a Vulnerability
If you discover a security vulnerability, **do not open a public issue with exploit details**. Instead, report it privately via **GitHub Security Advisories** ("Report a vulnerability" in the repository's **Security** tab) with:
- A clear description of the issue and affected component;
- Minimal steps to reproduce;
- Impact assessment (if known).

Maintainers review reports on a best-effort basis with no SLA or warranty obligation. See [`DISCLAIMER.md`](DISCLAIMER.md).
