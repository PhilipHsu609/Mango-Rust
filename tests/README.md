# Mango-Rust tests

| Tests | Where | Runner |
|---|---|---|
| Library modules | `#[cfg(test)]` in `src/` | `cargo test` |
| HTTP API, logins, command line | `tests/api/` | Playwright Test |
| Pages and reader in a browser | `tests/ui/` | Playwright Test |

Browser tests run twice: as `desktop` in Chromium and as `iphone` in WebKit, the engine of Safari. Those in `ui/desktop/` and `ui/iphone/` run in one of them only.

## Run

Needs Rust, Node.js 22.2+, `zip`, and the libarchive and pkg-config development packages. From the repository root:

```sh
npm ci && npm run build           # the CSS, which the pages need
npm --prefix tests ci
cd tests
npx playwright install --with-deps --only-shell chromium webkit   # asks for sudo

npm test                          # builds the server, then runs everything
npm test -- --project=api         # without browsers
npm test -- ui/reader.test.ts --project=iphone
npm test -- --ui                  # watch, step through and debug
```

A failed browser test leaves a trace with every step, request and screenshot. The output shows the command to open it.

### Without sudo

WebKit needs system packages. The browsers can run in Docker instead; use the version of `@playwright/test` in `package.json`:

```sh
docker run --rm --init --ipc=host --network host -u "$(id -u)" -e HOME=/tmp \
  mcr.microsoft.com/playwright:v1.66.1-noble \
  npx -y playwright@1.66.1 run-server --port 3000 --host 127.0.0.1

PW_TEST_CONNECT_WS_ENDPOINT=ws://127.0.0.1:3000/ npm test
```

## How it works

- `fixtures.ts` provides what tests ask for by name: `server`, the API as `admin` or `reader`, and `user`, a new user without reading progress. In `ui/`, the browser is logged in as that user.
- Each worker has its own server process, database and library, so files run in parallel. A file that changes `serverOptions` with `test.use` gets a server of its own, and `launch` starts one for a single test.
- Tests of one worker share its server. Use `user` for progress and sort orders, and undo or avoid changes to shared titles.
- `helpers/library.ts` writes the libraries. The one for browser tests has pages of a realistic size.
- `auth`, `auth-modes`, `cors` and `login-security` use plain `fetch`, because a cookie jar would hide what they check.

WebKit on Linux is not Safari on an iPhone: check real swipes, the toolbar and the home screen app by hand.
