# Tranquil gate

A Rust sidecar that creates passwordless Tranquil delegated accounts using the
requester's service auth. The requester is the sole initial controller with
Tranquil's owner scope preset. No provisioning account or password is needed.

`POST /xrpc/sh.tangled.delegation.createAccount` accepts:

```json
{"handle":"org.example","listServiceAuth":"<list JWT>"}
```

Obtain two fresh tokens from the user's PDS using
`com.atproto.server.getServiceAuth`. Both must target the **Tranquil PDS DID**:

- Bearer header: `lxm=farm.tranquil.delegation.createAccount`.
- `listServiceAuth`: `lxm=farm.tranquil.delegation.listControlledAccounts`.

The gate validates both signatures, audience, expiry, method, nonce, and matching
issuers. It forwards each token unchanged to its corresponding Tranquil endpoint.
Tokens must have a `jti` and a lifetime of at most five minutes, with issuance no
more than 30 seconds in the future. Replays are rejected. Jacquard signature
verification and Tangled’s shared claims policy cover signature, expiry, audience,
and replay checks; the maximum lifetime and future issuance checks are additional
gate policy. Creation and listing share the same lifetime validation.
The response is `{"did":"did:plc:…","handle":"org.example","controllerDid":"did:plc:…"}`.
The caller cannot supply an email, controller DID, or controller scopes.

The sidecar calls Deliberi's `sh.tangled.identity.resolveCommitters` with its own
signed service-auth token, as Knotmirror does. A DID-only response does not count
as a verified email. Resolver errors fail closed. Email addresses are not stored
on the new account.

Two or more currently controlled accounts deny creation. Requests are serialized
and creation continues if the HTTP caller disconnects. Run **one sidecar instance
per PDS**; the lock and replay cache are not shared between replicas. Tranquil
remains the source of truth across restarts. An upstream timeout can have an
ambiguous outcome: inspect controlled accounts before retrying. The quota counts
current grants, not lifetime creations or email addresses.

## Tranquil fork

Compose builds the sibling `../tranquil-pds` fork directly, using
`localinfra/tranquil.Dockerfile`; no patch is applied. Reusable middleware authenticates creation, listing, and OAuth binding.
The HTTP routes are `/xrpc/_delegation.createDelegatedAccount` and
`/xrpc/_delegation.listControlledAccounts`. Service-auth method bindings remain
`farm.tranquil.delegation.createAccount` and
`farm.tranquil.delegation.listControlledAccounts`; these are not HTTP routes.
The local lexicons under `lexicons/farm/tranquil/delegation` describe the payloads. Request and
response shapes at Tranquil remain unchanged. The controller is always the JWT
issuer, never a caller-supplied DID or JWT subject. Existing user authentication
continues to work.

Tranquil uses its existing registration setting:

- `INVITE_CODE_REQUIRED=false`: remote users may create delegated accounts.
- `INVITE_CODE_REQUIRED=true`: creation requires an existing active account on
  this same Tranquil PDS. No additional invite is needed.

Delegated accounts cannot create further delegated accounts. The gate's email and
two-account policy applies to requests through the gate; Tranquil also accepts
direct authenticated requests under its registration policy.

The local Dockerfile enables reqwest native CA roots alongside public web PKI roots, so the
Compose CA mount is trusted during cross-PDS OAuth.
Production Tranquil images need equivalent delegation and service-auth support.

## Configuration

Configuration uses Confique. Precedence is environment variables, an explicit
TOML file (`--config FILE` or `GATE_CONFIG`), `/etc/tranquil-gate/config.toml`,
then defaults. An explicitly selected file must exist; the system file is optional.
Existing environment-only deployments continue to work.

See [config.example.toml](config.example.toml). TOML keys match the variable names
below without `GATE_`, in lowercase (for example, `tranquil_url`). Logging uses
`[log]` with `format` (`text` or `json`) and `filter` (tracing directives).
`GATE_LOG_FORMAT` overrides `log.format`; `RUST_LOG` overrides `log.filter`.
Logging defaults to `info`, with Unix microsecond timestamps as in Bobbin.

```sh
tranquil-gate --config config.toml --check-config
tranquil-gate --config config.toml
```

`--check-config` validates configuration and client setup without starting a server.
It does not contact upstream services or print the signing key.


| Variable | Purpose |
| --- | --- |
| `GATE_DID` | Sidecar's public `did:web` identity for Deliberi requests |
| `GATE_SIGNING_KEY` | Base64-encoded 32-byte secp256k1 private key |
| `GATE_TRANQUIL_URL` | Tranquil base URL |
| `GATE_TRANQUIL_DID` | Tranquil's service-auth audience |
| `GATE_DELIBERI_URL` | Deliberi base URL |
| `GATE_DELIBERI_DID` | Deliberi's service-auth audience |
| `GATE_PLC_URL` | PLC directory base URL |

Optional: `GATE_BIND` (default `0.0.0.0:3100`), `GATE_EXTRA_CA_FILE` (PEM), and
`GATE_LOG_FORMAT` (default `text`), and `RUST_LOG` (default `info`). The public key is published at `/.well-known/did.json`. Add `GATE_DID`
to Deliberi's `DELIBERI_TRUSTED_SERVICE_DIDS` and serve its DID document over HTTPS.
`GET /xrpc/_health` checks liveness.

The web app uses `DELEGATION_URL` for the gate URL and `DELEGATION_DID` for the
**Tranquil PDS DID**. Its OAuth scope includes creation, listing, and delegation authorization.
Existing sessions need to sign in again to grant these permissions. Organization
setup is headless for local and remote controllers: it obtains a third service
JWT (`farm.tranquil.delegation.authorize`) for Tranquil, binds the OAuth PAR request
through `/oauth/delegation/auth-token`, approves permitted scopes through the
consent JSON APIs, and exchanges the authorization code using PKCE/DPoP.
The binding endpoint checks the issuer's existing delegation grant. Retrying
incomplete setup reuses the newly created organization.

## Local Compose

Compose configures Deliberi trust and serves the gate at
`https://delegates.tngl.boltless.dev`. The bundled signing key is for development.

```sh
podman compose build tranquil tranquil-gate
podman compose up -d tranquil init-accounts deliberi tranquil-gate caddy web
cargo test -p tranquil-gate
```

Recreate an older Caddy container to install the new network alias. The standard
seed process supplies verified email fixtures for Alice, Bob, Charlie, and David.
Obtain service auth from their regular PDS, targeting
`did:web:tranquil.tngl.boltless.dev`, and request a handle under
`tranquil.tngl.boltless.dev`.
