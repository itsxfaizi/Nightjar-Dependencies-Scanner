# Self-hosting and rollback

Nightjar is self-hosted only. This repository does not provide a hosted service,
accounts, or a managed endpoint.

## Prerequisites

- x86_64/linux host.
- Docker Engine with Buildx (Podman compatibility is out of scope).
- A hostname and TLS certificate if the service is reachable beyond localhost.
- A reverse proxy is recommended for public TLS, request limits, and rate
  limiting.

The backend must not be published directly to a public interface. Publish it to
host loopback and let the proxy expose the intended routes.

## Build

Build the candidate image. This generates vendored crates and the license bundle
from `Cargo.lock`. A first build needs the pinned base images, npm registry
access, and a populated Cargo cache or access to crates.io. After dependency
preparation, the Vite and Rust build steps run with networking disabled.

```sh
./scripts/container_build.sh nightjar-service:v1.0.0
```

To run from a source checkout instead, use Rust `1.100.1`, Node `24.24.0`, and npm `11.21.3`:

```sh
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
npm --prefix frontend run build
cargo build --locked --release -p nightjar-service
```

For an offline source build, populate the npm cache and Cargo registry, or prepare
the locked Cargo vendor tree while online. Then add `--offline` to both
`npm ci` and `cargo build`. The Vite build itself uses installed packages
and local assets. The Rust build fails if frontend output is missing or if its
source or output hashes differ from the build manifest. Regenerate the frontend
after changing its inputs. Do not copy `node_modules` or `dist` from a different
source revision.

The HTML shell uses `no-store`. Asset URLs use content hashes and are cached as
immutable for one year. Proxy the root, `/assets/`, `/api/scan`, and
`/licenses/frontend` on the same origin. Keep the baseline CSP.

Local build verification is separate from prebuilt image publication, which
remains blocked pending owner clearance for runtime, CA, and toolchain
redistribution. Frontend notices are served at `/licenses/frontend` and
included with local images alongside Rust notices.

The built binary binds `127.0.0.1:3000` by default.

## Run

```sh
docker run --rm \
  --read-only --tmpfs /tmp:rw,noexec,nosuid,size=64m \
  --cap-drop=ALL --security-opt no-new-privileges \
  -p 127.0.0.1:3000:3000 \
  --env NIGHTJAR_BIND_ADDR=0.0.0.0:3000 \
  --env NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR=100 \
  nightjar-service:v1.0.0
```

Use a positive integer for the hourly budget. If the variable is unset, there is
no hourly admission budget, but the process still allows at most four concurrent
scans. Do not use an unqualified `-p 3000:3000`, which publishes on all
interfaces.

Use Docker Buildx. Do not mount the Docker socket, add an
application volume, or grant capabilities.

## Reverse proxy sample

`deploy/nginx.conf` is a **sample**, not a production-validated configuration.
Replace the example hostname, certificate paths, quotas, and upstream details for
your host. It terminates TLS, proxies only the console and scan routes, rejects
`/ingest` at the edge, disables request buffering/cache/upstream retries for
scans, and forwards no client identity headers.

Key settings to retain or set explicitly:

- `client_max_body_size 8k;`
- per-IP request pacing and a global concurrent connection cap of four;
- proxy connect/read/send timeouts aligned with the 35-second scan deadline;
- TLS 1.2/1.3 and a modern certificate configuration;
- `Cache-Control: no-store` for scan responses;
- no forwarding of `X-Forwarded-For`, `X-Real-IP`, or forwarded proto to the
  application for identity decisions.

The sample uses placeholder certificate paths and an example hostname. It has
not been validated as a production ingress.

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `NIGHTJAR_BIND_ADDR` | `127.0.0.1:3000` | Bind address. The container image sets `0.0.0.0:3000`; publish only through the proxy. |
| `NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR` | unset | Optional hourly admission budget. Unset means no hourly budget; the four-scan concurrency limit remains. |

The service enforces an 8 KiB request body, four concurrent scans, a 35-second
scan deadline, a 25,000-occurrence cap, a 32 MiB report cap, and a 300-second
maximum `Retry-After`. There is no queue.

## Health checks

Through the proxy:

- `GET /` returns the console.
- `GET /app.js` and `GET /styles.css` return 200 with expected content types.
- `POST /api/scan` returns a report or a typed error.
- `GET /ingest` returns 404 at the edge.
- Unknown routes return 404.

Confirm the backend port is not reachable from outside the host.

## Operations

- Track 429/503/504 rates, upstream quota use, memory/CPU, and response sizes
  with host tooling.
- Keep bounded log retention; exclude repository URLs, request bodies, reports,
  provider payloads, and tokens from logs.
- Pause new scan admission on sustained upstream quota exhaustion or resource
  pressure; keep the console available.
- The service is stateless. There is no application data to migrate.

## Rollback

The service is stateless, so rollback is an image and proxy-configuration swap:

1. Stop accepting new scans and drain in-flight requests.
2. Stop the current container/proxy route.
3. Start the previously approved artifact from `a48df38` and its proxy configuration. Restart the Axum service and refresh the page so its matching shell and asset routes are used.
4. Run the health checks above and confirm the backend is not directly exposed.
5. Keep the previous image and configuration available until the new candidate
   is validated.

Do not roll back by changing scanner, parser, or dependency behavior. A
functionality change requires a new candidate and re-verification.

## Unverified for production

Production TLS/ingress behavior, remote GitHub Actions, manual accessibility,
and load/resource claims are not verified by this candidate. Validate them in
your own environment before relying on this deployment.
