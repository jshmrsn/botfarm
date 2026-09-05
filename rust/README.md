# Botfarm Rust workspace

The active rewrite preserves the existing JSON protocol while replacing the
browser/Kotlin stack:

| Crate | Responsibility |
| --- | --- |
| `botfarm-protocol` | Serde request/response, entity-component, config, replay, and WebSocket types |
| `botfarm-server` | Axum routes, WebSockets, simulation lifecycle and tick loop, multiplayer game rules |
| `botfarm-client` | Bevy ECS/rendering/input, background HTTP/WebSocket transport, egui panels |

## Run

From the repository root, use two terminals:

```sh
cargo run -p botfarm-server
cargo run -p botfarm-client
```

For the complete local development stack, place secrets in the ignored
`.env.local` and use `./dev.sh server`, `./dev.sh agent`, and `./dev.sh client`
in separate terminals. `./dev.sh doctor` checks the configuration without
printing secret values.

The server serves art from `client/public/assets`, avoiding a duplicate 366 MB
asset tree. The old source directories are intentionally retained until API
consumers have migrated.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `BOTFARM_BIND` | `127.0.0.1:5001` | Axum listen address |
| `BOTFARM_PUBLIC_DIR` | `client/public` | Static asset root |
| `BOTFARM_ADMIN_SECRET` | unset | Enables admin-secret validation |
| `BOTFARM_AGENT_SERVER_ENDPOINT` | `http://127.0.0.1:5002` | Existing `/api/sync` agent service |
| `BOTFARM_SERVER_URL` | `http://127.0.0.1:5001` | Client HTTP/WebSocket origin |

## Protocol compatibility

Outbound messages keep the original top-level `type` discriminator. Components
and configs use the same discriminator and camel-case fields. Entity changes are
sent as complete upserts (`EntityCreatedWebSocketMessage`); this was already an
idempotent path in the original client and makes the migration robust while the
shared model evolves. The replay endpoint is `GET
/api/replay/{simulation_id}`.
