# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/). Releases will list Wasm hashes and deployed addresses per network.

## [Unreleased]

### Added

- Cargo workspace pinned to `soroban-sdk = "=30.0.0"` with the standard Soroban release profile.
- `vikaproof-shared` crate: shared types, cross-contract client interfaces, TTL helpers and event conventions.
- Scaffolds for the Attestation Registry, Project Escrow, Project Factory and Site Registry: interfaces, storage keys, types, errors and event names. Function bodies are `todo!()` except `version()`.
- `integration-tests` crate with a `Setup` helper.
- CI (lint, test, Wasm build), `justfile`, repo docs, ADR template, threat model.
- Code of Conduct (Contributor Covenant 2.1).
- ADR 0001 accepted: build our own Project Escrow.

### Changed

- Specification bumped to v0.2. See "Changes since v0.1" in `docs/spec.md`.
