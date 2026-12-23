# PJBL single-VPS deployment

This deployment is designed for the shared Caddy ingress on `10.0.0.194`.

## Layout

```text
/opt/pjbl                 # git clone
/opt/pjbl/deploy/.env     # secrets, never committed
/opt/pjbl/deploy/sousou   # locally built Linux x86_64 binary
```

The app container listens on `127.0.0.1:18098`; the shared ingress maps
`pjbl.ioi.net.cn` to it.

## Build the binary locally

The release binary is cross-compiled on the developer machine (no server-side
Rust build). On Windows, `cargo-zigbuild` + Zig is used:

```powershell
cargo zigbuild --release -p sousou-server --bin sousou `
  --target x86_64-unknown-linux-gnu.2.38
```

The default build uses the deterministic `hybrid_hash` / `cloud_api`
embedding backends. Local ONNX is optional and is not compiled into the
deployment binary; build with `--features sousou-index/local_onnx` if needed.

Copy `target/x86_64-unknown-linux-gnu/release/sousou` to
`/opt/pjbl/deploy/sousou` over the LAN.

## Build and start the runtime image

```bash
cd /opt/pjbl/deploy
chmod +x build-runtime-image.sh
./build-runtime-image.sh
docker compose -f docker-compose.server.yml up -d
docker compose -f docker-compose.server.yml ps
docker compose -f docker-compose.server.yml logs --tail=100 app
```

`build-runtime-image.sh` copies the host CA bundle into the build context and
builds `pjbl-app:latest` from `Dockerfile.runtime`; it does not compile Rust on
the server.

## Ingress

The shared ingress lives in the jizhang repository at
`/opt/aaa/deploy/Caddyfile.ingress`. The PJBL block is:

```caddyfile
@pjbl host pjbl.ioi.net.cn
handle @pjbl {
    reverse_proxy 127.0.0.1:18098
}
```

No-cache paths include `/api/payments/*` so EPUSDT callbacks are never cached.

## EPUSDT

PJBL uses the self-hosted GMPay v2 endpoint. The callback URL is:

```text
https://pjbl.ioi.net.cn/api/payments/epusdt/notify
```

Keep the PID and secret key only in `/opt/pjbl/deploy/.env` (mode `600`).
`EPUSDT_SECRET_KEY` is the same value as `EPUSDT_API_KEY` in the jizhang env.

## Notes

- `CRAWLER_ENABLED=false` is the safe default for this host; enable only after
  Telegram MTProto credentials and a rate-limit plan are in place.
- `TELOXIDE_TOKEN` is intentionally empty in the initial deployment; the web
  admin and HTTP search API run without a bot token. Add a dedicated token to
  enable the Telegram bot and `/wallet`.
- The deployment uses PostgreSQL 16, Redis 7 and Qdrant from
  `docker-compose.server.yml`.
## Telegram Bot

`api.telegram.org` is blocked from this VPS. Set the relay base URL in
`deploy/.env`; the relay path is a shared secret and must never be committed:

```env
BOT_API_BASE=https://your-relay.example/your-path
TELOXIDE_TOKEN=<BotFather token>
BOT_USERNAME=<bot username without @>
BOT_MATRIX_CONFIG=
```

Restart the app after changing it. PJBL uses the relay for all Bot API calls,
including long polling and the Mini App menu button. The bot sets its menu
button to `PUBLIC_BASE_URL/feed` automatically; no webhook is needed.

For group search, disable privacy mode for the bot in BotFather (`/setprivacy`
-> Disable) and re-add it to existing groups. Inline search needs `/setinline`;
it is not required for private or group search. To receive `chosen_inline_result`
updates, also set `/setinlinefeedback` to 100% (or at least 10%) for **every**
system Bot and for each user-cloned Bot (the owner must do this in their own
BotFather; the platform cannot set it). Without it, Inline selections are not
recorded as `inline_chosen` events; ordinary Bot/MiniApp result links stay
direct `t.me` links and are intentionally untracked.