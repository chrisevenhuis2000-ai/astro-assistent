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

## Ondertekening aanzetten (stappen voor de beheerder)

De release-workflow is er al op voorbereid. Hij ondertekent pas zodra stap 4 gedaan is; tot
dan blijft de installer ongetekend en werkt alles zoals nu.

1. **Voorwaarden in GitHub.** Zet tweestapsverificatie (MFA) aan op je GitHub-account. De
   repository moet openbaar blijven.
2. **Aanvragen** op [signpath.org/apply](https://signpath.org/apply). Gebruik:
   - project: Nightgazer, <https://github.com/chrisevenhuis2000-ai/astro-assistent>;
   - licentie: MIT;
   - downloadpagina: de releases van de repository;
   - code signing policy: deze pagina (`docs/nightgazer/ondertekening.md`);
   - privacybeleid: `PRIVACY.md`.
   SignPath Foundation beoordeelt de aanvraag; dat kan enkele dagen tot weken duren.
3. **Na toelating, in SignPath:**
   - maak (of open) het project met slug `nightgazer` en koppel het aan deze repository als
     *trusted build system* (GitHub.com);
   - maak een artifactconfiguratie met slug `setup` en plak de inhoud van
     `.signpath/artifact-configurations/setup.xml`;
   - maak een signing policy met slug `release-signing` (handmatige goedkeuring, MFA);
   - maak een CI-gebruiker met een API-token en geef die *Submitter*-rechten op die policy.
4. **In GitHub** (*Settings* > *Secrets and variables* > *Actions*):
   - geheim `SIGNPATH_API_TOKEN` = het API-token;
   - variabele `SIGNPATH_ORGANIZATION_ID` = je SignPath-organisatie-ID;
   - alleen als je andere slugs koos: variabelen `SIGNPATH_PROJECT_SLUG` en
     `SIGNPATH_POLICY_SLUG`.
5. **Bij elke release** wacht de workflow (max. een uur) tot je het ondertekenverzoek in
   SignPath goedkeurt. Daarna controleert hij de handtekening en zet de ondertekende
   `Nightgazer-Setup-<versie>.exe` in de release.

Alleen de installer wordt ondertekend; daar kijkt Windows SmartScreen naar bij het downloaden.
Updates die de app zelf binnenhaalt gaan niet langs SmartScreen.
