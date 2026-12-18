# Code signing policy

*(Nederlands hieronder.)*

Windows releases of Nightgazer (`Nightgazer-Setup-<version>.exe` and the programs inside) are
built from this public repository by GitHub Actions on GitHub-hosted runners
(`.github/workflows/rust-release.yml`) and are intended to be code signed.

Free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org). *(Applies once the project has been accepted by
SignPath Foundation; until then releases are unsigned.)*

## Team roles

| Role | Members |
|---|---|
| Committers and reviewers | [Repository owner](https://github.com/chrisevenhuis2000-ai) |
| Approvers (approve every signing request) | [Repository owner](https://github.com/chrisevenhuis2000-ai) |

Changes from anyone else arrive as pull requests and are reviewed before they are merged.
All team members use multi-factor authentication for GitHub and SignPath.

## What gets signed

Only binaries built from this repository's own source: `nachtwacht.exe`, `nachtwacht-cli.exe`
and the Inno Setup installer that contains them. Every release is approved manually.

## Privacy

See the [privacy policy](../../PRIVACY.md). Nightgazer collects no personal data and has no
telemetry. It contacts only the public services listed there, and only when the user uses the
matching feature. The privacy policy is shown during installation.

---

## Nederlands

Windows-releases van Nightgazer worden door GitHub Actions gebouwd uit deze openbare repository
en worden (na toelating door SignPath Foundation) digitaal ondertekend via SignPath. Elke
ondertekening wordt met de hand goedgekeurd door de eigenaar van de repository. Alleen
programma's uit de eigen broncode worden ondertekend. Zie het [privacybeleid](../../PRIVACY.md).
