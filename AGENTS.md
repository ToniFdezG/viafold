# Working on Viafold

Read [README.md](README.md), [the architecture](ARCHITECTURE.md) and
[the contribution guide](CONTRIBUTING.md) first. Write documentation,
identifiers, comments and commits in English. Reply to the user in their
language.

- Keep one resident network per city. Keep adapters outside search code.
  Do not disable schedule validation to improve measured performance.
- Retain only upstream code needed by a documented capability. Preserve
  licenses and attribution. Update [the import record](THIRD_PARTY.md)
  with revisions, original paths and the scope of each adaptation.
- Every change to travel semantics needs a failing case first and a
  documented explanation of the corrected behavior. Include seconds,
  unreachable pairs, walk limits and transfer boundaries in checks.
- Use `./scripts/check`. Run the demo for CLI changes. Follow
  [the measurement guide](docs/measurements.md) for performance changes.
  Use Python 3.13 through uv for local Python helpers.
- Maintain [the daily log](CHANGELOG.md) in newest-first order and
  [release notes](RELEASES.md) for changes that affect users. Store
  additional local results outside Git under `research-evidence/`.
- Commit independently verified work locally after staged diff review.
  Preserve unrelated work. Push, distribute or change visibility only
  when requested. Follow [the security policy](SECURITY.md).
