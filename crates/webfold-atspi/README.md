# Webfold AT-SPI desktop adapter

Rust port of webfold-ai/cubicle atspi-perception (Apache-2.0, TWN Group Pty Ltd). Source snapshot from main on 2027-01-02. Modified lib, session and tree, new tools adapter. Build independently on Linux with cargo test --locked --manifest-path crates/webfold-atspi/Cargo.toml. This isolates the desktop dependencies from browser-only and Workers builds.

The trusted host creates one tools::DesktopTools per authorised Computer using bind with a private unix:path=/… bus, exact application names (ASCII case insensitive), a takeover ActGate and a durable AuditJournal. Use tools::definitions and dispatch through call on the same instance. Check the current tenant, grant and lease before each read or action and drop the instance on revocation. The host must isolate the bus. Application names are filtering hints, never an identity boundary. Do not bind the operator desktop or accept bus addresses from clients.

desktop_observe returns the session, revision and supported handles. desktop_act takes session_id, revision, handle and action, and returns the effect plus a new observation. After errors re-observe before deciding whether to act again. Tool arguments cannot select a bus. No raw input backend is attached. Registry read failures propagate. Cubicle retains bus lifecycle, tenancy, sandbox, display and input arbitration.

Review stage. This library has no public HTTP route or automatic MCP registration. A host still needs to bind it behind the existing authenticated session and run private bus, takeover, revocation and cross-tenant integration tests before exposure. Cubicle remains operational on its existing implementation until the consumer migration.
