# Agent-Orchestration Starter Kit

- Editions: github
- Format version: 1.7
- Release version: 3.0.0 (public release number, a separate sequence from the Format version; this MAJOR release removes the retired local edition from the mainline CLI, batch entry point and release package, so it is not backward compatible for existing local installs even though Format 1.7 is unchanged. Tag v3.0.0 does NOT satisfy the historical VERSION_MATCH rule, which requires tag major.minor == format_version. An updater that declares Format 1.7 in its explicit compatibility matrix, such as the published v2.0.0 updater, can pass VERSION_MATCH for it; the published v1.7.0 updater rejects it. Passing VERSION_MATCH is not proof that installation or upgrade succeeds: the published v2.0.0 updater stops on the removed editions/local files, keeps the project data, and a manual migration is required. This release still ships kit/orchestration.md.)
