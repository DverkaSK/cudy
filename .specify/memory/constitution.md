<!--
Sync Impact Report
- Version change: 1.0.0 → 1.1.0 (2026-12-09)
- Modified sections: Scope and Constraints (foreign traffic through a VPN is now in scope;
  geoblocks and IP-level blocks moved out of "out of scope"); V. LAN Only, No Secrets in Git
  (subscription URLs and VPN credentials named as secrets)
- Baseline changed with it: 00-overview.xml (scope, D-VPN), new 08-vpn.xml
- Templates requiring updates: none

Previous report:
- Version change: template → 1.0.0
- Added principles: I. Baseline XML Is the Source of Truth; II. Honest Confidence;
  III. No Routine Maintenance (NON-NEGOTIABLE); IV. Upstream First; V. LAN Only, No Secrets in Git
- Added sections: Scope and Constraints; Workflow and Quality Gates; Governance
- Removed sections: none
- Templates requiring updates: none. plan-template.md reads the constitution at
  runtime for its Constitution Check; spec-template.md and tasks-template.md need no change.
- Deferred items: none
-->

# cudy Constitution

## Core Principles

### I. Baseline XML Is the Source of Truth

What has been researched and decided about the router lives in `baseline/*.xml`, checked
against `baseline/spec.xsd`. Spec Kit artifacts (`specs/NNN-*/spec.md`, `plan.md`,
`tasks.md`) describe a single piece of work and MUST cite the baseline items they rely on
in the form `02-zapret2.xml#D-MODE`. When work changes a fact, decision or requirement, the
same change MUST update the baseline XML. A feature spec must never contradict the baseline
silently. `python tools/validate.py` MUST pass before every commit.

### II. Honest Confidence

Every baseline fact carries a status: `verified` (read in source code or docs, or
measured), `reported` (third-party or general knowledge, not checked on the device) or
`assumption` (reasoning only). A status MUST NOT be raised without new evidence, and the
evidence goes into `sources`. Claims about the router's behaviour stay `reported` or
`assumption` until tested on the real device.

### III. No Routine Maintenance (NON-NEGOTIABLE)

The owner does not do scheduled chores: no weekly list reviews, no periodic cleanups, no
manual re-installs after upgrades. Each part MUST either run untouched or repair itself. A
manual step is acceptable only as a reaction to a visible breakage, and it MUST then be
written down as a short procedure in the baseline (see `02-zapret2.xml#SEC-TROUBLESHOOT`).

### IV. Upstream First

zapret2 and tg-ws-proxy run as upstream code, unmodified where possible. Needed changes go
upstream as pull requests. A private fork or rewrite (for example tg-ws-proxy in Rust)
requires a measured reason recorded in the baseline, such as CPU saturation on the router,
not a preference.

### V. LAN Only, No Secrets in Git

Router services (LuCI, SSH, tg-ws-proxy) MUST NOT be reachable from WAN. Real secrets (the
proxy secret, passwords, keys, VPN subscription URLs and server credentials) MUST NOT be
committed. Configuration in this repo uses
placeholders such as `YOUR_SECRET`.

## Scope and Constraints

- Hardware: Cudy WR3000U v1 on OpenWrt (mediatek/filogic, aarch64, 512 MiB RAM, 256 MiB
  flash; see `01-router.xml`).
- In scope: DPI bypass with zapret2, Telegram access with tg-ws-proxy, foreign traffic
  through a VPN from the owner's VLESS subscription (this covers geoblocks and IP-level
  blocks; see `08-vpn.xml`), control through LuCI.
- Out of scope: choosing or paying for a VPN provider, and running a VPN server of our own.
- Repository language is English.

## Workflow and Quality Gates

- New work follows Spec Kit: `/speckit-specify` → `/speckit-plan` → `/speckit-tasks` →
  `/speckit-implement`, with `/speckit-clarify` when requirements are unclear.
- Each plan's Constitution Check MUST confirm principles I-V, and name any baseline item it
  changes.
- Work on the router is done only after its acceptance criteria pass on the real device. A
  result seen only on a development machine does not count.
- Commits use a single imperative title line.

## Governance

This constitution overrides other practices in the repo. Amend it with `/speckit-constitution`
and record each amendment in the Sync Impact Report. Versioning: MAJOR when a principle is
removed or redefined, MINOR when a principle or section is added, PATCH for wording.
Reviews of any change check compliance with principles I-V.

**Version**: 1.1.0 | **Ratified**: 2026-12-09 | **Last Amended**: 2026-12-09
