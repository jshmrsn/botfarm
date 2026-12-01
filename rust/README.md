# Botfarm Rust workspace

The active rewrite preserves the existing JSON protocol while replacing the
browser/Kotlin stack:

| Crate | Responsibility |
| --- | --- |
| `botfarm-protocol` | Serde request/response, entity-component, config, replay, and WebSocket types |
| `botfarm-server` | Axum routes, WebSockets, simulation lifecycle and tick loop, multiplayer game rules |
| `botfarm-client` | Bevy ECS/rendering/input, background HTTP/WebSocket transport, egui panels |
| `botfarm-agent` | Axum `/api/sync` agent service, OpenAI Responses API integration, memory, and validated JSON actions |

## Run

From the repository root, use three terminals:

```sh
cargo run -p botfarm-server
cargo run -p botfarm-agent
cargo run -p botfarm-client
```

For the complete local development stack, place secrets in the ignored
`.env.local` and use `./dev.sh server`, `./dev.sh agent`, and `./dev.sh client`
in separate terminals. `./dev.sh doctor` checks the configuration without
printing secret values.

To run the Bevy client as WebAssembly instead, start the server and then run:

```sh
./dev.sh web
```

This uses Trunk to rebuild on changes, serves the canvas client at
`http://127.0.0.1:3005`, connects it to the configured simulation server, and
opens the browser. It requires `trunk` and the
`wasm32-unknown-unknown` Rust target. Override the defaults with
`BOTFARM_WEB_BIND`, `BOTFARM_WEB_PORT`, and `BOTFARM_SERVER_URL`.

`./dev.sh agent` starts the Rust agent by default. The original Kotlin/Ktor
implementation remains available unchanged as a reference through `./dev.sh
agent-kotlin`.

For multiplayer farming, create a **No Agents** simulation and use **Farm exchange → Invite** to share its code. Another player can use **Join by code** on the same server. See the [farming guide](../docs/how-to-play.md#farm-together) for the garden-to-kitchen shipping, shared market orders and farm training.

The Bevy client loads its 3D scenery, articulated farmer parts and item thumbnails from `client/public/assets/farm3d`. The desktop build reads this directory from the checkout and the web build requests the same files from the server. To rebuild the bundled glTF library and thumbnails, run `python3 scripts/build_farm_art.py` with Pillow installed. Source geometry lives in `scripts/farm_art`.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `BOTFARM_BIND` | `127.0.0.1:5001` | Axum listen address |
| `BOTFARM_PUBLIC_DIR` | `client/public` | Static asset root |
| `BOTFARM_DATABASE_URL` | `sqlite://botfarm.sqlite?mode=rwc` | SQLite login/session database |
| `BOTFARM_AUTH_REQUIRED` | `false` | Require a valid email-login session for simulation HTTP and WebSocket access |
| `BOTFARM_AUTH_TOKEN_SECRET` | temporary random key | Stable 32-byte hex key used to digest codes and session tokens; required when auth is enabled |
| `BOTFARM_TRUST_PROXY_HEADERS` | `false` | Use the first valid `X-Forwarded-For` address for OTP throttling; enable only behind a trusted proxy |
| `BOTFARM_MAIL_MODE` | `development` | `development` logs login codes; `resend` delivers them by email |
| `BOTFARM_RESEND_API_URL` | `https://api.resend.com/emails` | Resend email endpoint |
| `BOTFARM_RESEND_API_KEY` | unset | Resend API key; inject as a secret |
| `BOTFARM_RESEND_FROM` | unset | Sender on a verified Resend domain |
| `BOTFARM_ADMIN_SECRET` | unset | Enables admin-secret validation |
| `BOTFARM_AGENT_SERVER_ENDPOINT` | `http://127.0.0.1:5002` | Simulation server's `/api/sync` agent service |
| `BOTFARM_SERVER_URL` | `http://127.0.0.1:5001` | Client HTTP/WebSocket origin |
| `BOTFARM_AUTO_SIMULATION` | unset | Connect the desktop client directly to a simulation id (useful for local QA) |
| `BOTFARM_AUTO_INSPECT` | unset | Open an entity by ID or character name, or open `wardrobe`, `exchange/farmstead`, `exchange/freight` or `exchange/market` after connecting (local QA) |
| `BOTFARM_INSPECTOR_DEBUG` | unset | Start the entity inspector with telemetry and raw component data expanded (`1`/`true`) |
| `BOTFARM_SCREENSHOT_PATH` | unset | Capture the primary game window after three seconds and again on F12 (local visual QA) |
| `BOTFARM_USER_ID` | saved guest identity | Override the desktop guest profile, for example to run a second farmer locally |
| `BOTFARM_USER_SECRET` | saved guest secret | Set together with the user ID when testing multiple local identities |
| `BOTFARM_AGENT_BIND` | `127.0.0.1:5002` | Rust agent listen address |
| `BOTFARM_OPENAI_API_KEY` | unset | OpenAI API key (load from ignored `.env.local`) |
| `BOTFARM_OPENAI_MODEL` | `gpt-5.6-luna` | Responses API model used for decisions |
| `BOTFARM_OPENAI_REASONING_EFFORT` | `low` | Model reasoning effort |
| `BOTFARM_AGENT_COOLDOWN_SECONDS` | `5` | Minimum time between model calls for each agent |
| `BOTFARM_OPENAI_BASE_URL` | `https://api.openai.com/v1` | Responses-compatible API base URL |
| `BOTFARM_OPENAI_INPUT_COST_PER_MILLION` | `0.20` for the default model | Input-token price used by legacy cost accounting |
| `BOTFARM_OPENAI_OUTPUT_COST_PER_MILLION` | `1.20` for the default model | Output-token price used by legacy cost accounting |

## Protocol compatibility

Outbound messages keep the original top-level `type` discriminator. Components
and configs use the same discriminator and camel-case fields. Entity changes are
sent as complete upserts (`EntityCreatedWebSocketMessage`); this was already an
idempotent path in the original client and makes the migration robust while the
shared model evolves. The replay endpoint is `GET /api/replay/{simulation_id}`.
When authentication is required, replay requests use `Authorization: Bearer
<user secret>`.
