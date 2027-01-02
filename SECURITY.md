# Security

This file describes what Mango-Rust protects, against whom, how well it does so today, and what to improve next.

State: 2026-12-27, v0.2.18 with the dependency updates that follow it. Evidence is marked **tested** (reproduced on a local server) or **code** (found by reading the source).

## Reporting a vulnerability

Do not open a public issue. Use **Security → Report a vulnerability** on GitHub. Only the latest release gets fixes.

## What is protected

| Asset | Why it matters |
|---|---|
| Library files | Admins can move them, and delete them permanently, from the web UI |
| Reading habits and library contents | Private; reveals what a person reads |
| Passwords and login tokens | In the database: bcrypt hashes, but tokens in plain text |
| Admin access | Manages users, edits metadata, uploads covers, moves and deletes files |
| The host | The server parses untrusted archives and images, with libraries written in C |

## Trust boundaries

```mermaid
flowchart LR
  A[Anonymous visitor] -->|login page, static files| P
  W[Other website in a user's browser] -->|cross-site requests| P
  U[Reader or admin] -->|session cookie, Basic, Bearer| P[Reverse proxy]
  P -->|plain HTTP| M[Mango-Rust]
  M --> D[(Database, info.json, uploads)]
  M -->|read, move, delete| L[Library]
  F[Downloaded archives] --> L
```

| Who | Trusted with |
|---|---|
| Admin | Everything in the app, but not the host |
| Reader | Reading and downloading the whole library, own progress. There are no per-title permissions |
| Anonymous visitor | Login page and static files only |
| Other websites, including other apps on the same domain | Nothing |
| Archives and images | Nothing: they usually come from the internet |
| Reverse proxy, host, whoever can write to the library or data folder | Fully trusted |

## What already works

- Every page and API route needs a login, except the login itself, logout and static files. Every admin route checks admin rights on the server.
- Passwords are hashed with bcrypt. Login tokens and session IDs are random, and every login gets a new session ID.
- After 5 wrong passwords in a row a username has to wait 30 seconds, then longer each time, up to 5 minutes. This covers the login form, the API and Basic auth. Unknown usernames behave the same, so they cannot be told apart (**tested**).
- Password checks run apart from other requests and only a few at a time. With 40 clients guessing, the login page still answers in under 1 ms (**tested**).
- Failed logins are logged with the username, the connecting address and `X-Forwarded-For`.
- A new password ends the user's other sessions, and "Log out other devices" does so without one (**tested**).
- Visitors without a login store nothing in the database, and expired sessions are deleted daily (**tested**).
- The session cookie is `HttpOnly` and `SameSite=Strict`, so browsers do not send it along with requests from other sites (attributes **tested**). When the proxy reports HTTPS, it is also `Secure` (**tested**).
- Changes sent by pages of other sites are refused, including other apps on the same domain or machine. Browsers name the sending site in `Sec-Fetch-Site`, or in `Origin` over plain HTTP (**tested** in a browser with a valid login).
- With `disable_login` or a proxy login, other sites cannot read the API either (**tested**).
- The proxy login header is believed only from the addresses in `auth_proxy_addresses`; Mango does not start without them (**tested**).
- Templates escape names; SQL uses bound parameters; the app's own code has no `unsafe`.
- Pages and covers are looked up by ID. No file path is taken from a request, and archives are never unpacked to disk.
- Memory use has limits (**tested**). A page may unpack to 128 MB at most, so a crafted 0.7 MB archive is refused instead of filling 700 MB. Images decoded at the same time share 512 MB. Books are sent piece by piece, whatever their size.
- Uploaded covers can have up to 32 MB and must contain an image (**tested**).
- SVG files are served with a policy that blocks scripts.
- Deleting a file needs its current size and modification time, never follows a link to its target, and is logged with the admin's name.
- Moving files stays inside the library: a new folder is a single name without slashes or a leading dot (**tested**). Files are never replaced, and moves are logged with the admin's name.
- Release images carry a build provenance attestation.

## Weaknesses

No serious weakness is known.

### Medium

| # | Weakness | Evidence | Fix |
|---|---|---|---|
| M7 | **The database is readable by every account on the host** (mode 644), including the tokens | **tested** | Create it with mode 600; store only hashes of tokens |
| M8 | **The container runs as root**, so a flaw in an archive or image parser gets root in the container | **code** | Run as an unprivileged user; document a read-only root file system |

### Low

| # | Weakness | Evidence | Fix |
|---|---|---|---|
| L1 | No `Content-Security-Policy`, `X-Frame-Options`, `X-Content-Type-Options` or `Referrer-Policy` | **tested** | Add them; a strict policy needs the inline theme scripts moved or hashed |
| L2 | The first admin password stays in the log | **code** | Force a change at first login |
| L3 | Passwords need only 6 characters, and only ASCII is allowed | **code** | Require 10 for new passwords; allow Unicode |
| L5 | Links inside the library are followed, so whoever can write there can make Mango serve any file it can read | **code** | Accept as documented, or refuse links that leave the library |
| L7 | Base image `alpine:latest` and most GitHub Actions are not pinned to a fixed version | **code** | Pin them; let Dependabot update them |

### Dependencies

The **Dependency Audit** workflow checks all Rust and npm packages against the known advisories every Monday and whenever they change. It fails on a vulnerability, and only warns about packages that are no longer maintained.

Three advisories are accepted, with reasons in `.cargo/audit.toml`:

| Package | Problem | Why it is accepted |
|---|---|---|
| `sqlx` 0.7.4 | Values above 4 GiB can be misread | Concerns network protocols; Mango uses SQLite |
| `libsqlite3-sys` 0.27.0 | A crafted database can leak memory | Needs write access to the data folder |
| `rsa` 0.9.10 | Timing attack on private keys | Belongs to MySQL support, which is not compiled |

The first two need a newer `sqlx`, which the session store does not support yet in the version used here.

`libarchive` comes from Alpine when the image is built. The workflow does not check it, and only a new image updates it.

## Order of work

1. **Container and files:** M7, M8, L7.
2. **The rest:** L1, L2, L3, L5.

Done: H1, H2, H3, H5, M3 and M6 (login and sessions), H4, M2, M4 and M5 (cross-site requests), M1 and L4 (memory), L6 (dependency checks). Numbers are not reused.

Each fix needs a test that fails without it. Update this file in the same change.

## Running it safely today

- Prefer a VPN to a public address. If it must be public, put a proxy with HTTPS, rate limits and its own login in front.
- Do not use `disable_login` with an admin as the default user.
- With `auth_proxy_header_name`, make sure the proxy overwrites that header in every request. In a container network, all clients can appear to come from one address, so do not publish Mango's own port as well.
- The proxy must pass on `Host` and set `X-Forwarded-Proto`. Redirect HTTP to HTTPS: a login over HTTPS does not work over HTTP.
- Do not mount the library read-only: Mango saves progress in `info.json` files there. Keep a backup instead.
- Set a memory limit for the container.
- Use long passwords, read with a non-admin account, and keep the data folder private (`chmod 700`).
- After losing a device, use "Log out other devices" on the page for changing the password.

## Accepted risks

- Whoever knows a username can keep it waiting by sending wrong passwords. Sessions that are already logged in go on working. Counting per address would avoid this, but behind a proxy or container network all visitors can appear to share one address.
- With `disable_login`, a page on the internet can still reach Mango by pointing its own name at Mango's address (DNS rebinding). Use a login to prevent this.
- Another app on the same domain can log a user out.
- The waits are kept in memory, so a restart clears them.
- Admins can delete library files and lock out other users.
- Every reader can download the whole library.
- Anyone with access to the host, the proxy or the data folder controls Mango.
- Nothing protects against overload from many well-behaved requests at once. A logged-in user can still use a lot of memory by asking for many pages of the largest allowed size.
