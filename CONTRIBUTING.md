# Contributing to Open Skydive

Thank you for your interest in contributing to **Open Skydive**! We welcome bug reports, documentation improvements, new provider adapters, UI enhancements, and Windows interaction improvements.

## Core Design Principles

Before submitting changes, please keep these principles in mind:

1. **Provider Independence:** Never hardcode a single AI vendor, API URL, or model ID. All AI traffic must flow through the `EndpointManager` and `AiProviderAdapter` abstraction.
2. **No Plaintext Secrets:** Credentials must always be stored via `CredentialStore` (Windows Credential Manager / DPAPI) and redacted from logs, errors, and exports.
3. **User Control & Safety:** Consequential actions and untrusted on-screen content must remain subject to `safety::assess_action`, confirmation gates, and immediate `CancellationToken` interruption.
4. **Offline-Testable:** Automated tests must never require live API keys or external internet access. Use the local mock HTTP/SSE server in `src-tauri/tests/integration_tests.rs`.
5. **MIT Compatibility:** Do not add proprietary or license-incompatible dependencies that restrict open-source redistribution.

## Local Development Workflow

1. Fork and clone the repository.
2. Install dependencies:
   ```powershell
   npm install
   ```
3. Verify tests pass before making changes:
   ```powershell
   npm run typecheck
   npm run test
   .\scripts\with-msvc.ps1 cargo test --manifest-path src-tauri\Cargo.toml
   ```
4. Create a feature branch (`git checkout -b feat/my-improvement`).
5. Implement your change along with unit/integration tests and documentation updates.
6. Run the full verification suite:
   ```powershell
   npm run typecheck
   npm run test
   npm run build
   .\scripts\with-msvc.ps1 cargo test --manifest-path src-tauri\Cargo.toml
   ```
7. Open a Pull Request describing the motivation, architectural impact, and verification steps.

## Adding a New AI Protocol Adapter

To support an additional wire protocol (for example, a native non-OpenAI provider format):

1. Add a variant to `ApiProtocol` in `src-tauri/src/models.rs` and mirror it in `src/types/index.ts`.
2. Create an adapter module under `src-tauri/src/ai/` implementing the `AiProviderAdapter` trait (`complete`, payload builder, non-streaming parser, and SSE streaming parser).
3. Register the adapter in `EndpointManager::new` inside `src-tauri/src/ai/mod.rs`.
4. Add protocol selection UI support in `src/components/EndpointManager.tsx`.
5. Add mocked HTTP/SSE integration tests in `src-tauri/tests/integration_tests.rs`.

## Code of Conduct

All participants are expected to uphold our [Code of Conduct](CODE_OF_CONDUCT.md).
