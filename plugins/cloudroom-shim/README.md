# Cloudroom Advisory Shim

This directory provides a minimal Rust integration snippet (`lib_snippet.rs`) showing how a host orchestrator like Cloudroom can consult Switchboard before dispatching a model turn:

1. **In-process (`switchboard-core` + `switchboard-providers`)**: Zero network hop; ideal when Cloudroom embeds the router directly.
2. **Daemon (`switchboardd` over Unix socket)**: Consults `~/.switchboard/switchboard.sock` with a short timeout and fails open on error.

Neither integration scrapes third-party OAuth/session tokens or intercepts TLS traffic.
