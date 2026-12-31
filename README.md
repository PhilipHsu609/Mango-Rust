# Mango-Rust

A self-hosted manga server in Rust, based on Mango.

## Run with Docker

```sh
docker run -d --name mango-rust -p 9000:9000 \
  -v "$HOME/manga:/root/mango" \
  -v "$HOME/.config/mango:/root/.config/mango" \
  ghcr.io/philiphsu609/mango-rust:latest
```

Open <http://localhost:9000>. On a fresh database, the server creates an `admin` account and prints its random password in `docker logs mango-rust`.

### Image retention

GHCR cleanup runs every Sunday at 03:17 UTC and retains the five newest version-tagged builds, including their platform manifests and attestations. Older image versions are removed; Git tags and GitHub Actions build caches are unaffected.

The **Clean Up GHCR Images** workflow also supports manual runs. Its `dry_run` option defaults to a preview; disable it to apply cleanup.

## iPhone app

`ios/` has an app for iOS 26 with the website's features, plus downloads for reading without a connection. It is not in the App Store: install it with [LiveContainer](https://github.com/LiveContainer/LiveContainer), SideStore or AltStore. Add this source there, then install Mango from it:

```text
https://github.com/PhilipHsu609/Mango-Rust/releases/latest/download/source.json
```

The app asks GitHub for a newer version when it is opened, and shows it in its settings. All versions are on the [releases page](https://github.com/PhilipHsu609/Mango-Rust/releases).

## Features

- Multi-user reading, progress tracking, search, sorting, and tags
- OPDS catalog and ZIP/CBZ, RAR/CBR, and 7z/CB7 archives
- Admin tools for users, library scans, missing items, and thumbnails

Plugin, subscription, and MangaDex queue endpoints are not implemented.

## Mango data and configuration

Mount your existing database and library at the paths configured by `DB_PATH` and `LIBRARY_PATH`. Rust applies database migrations and rebuilds incompatible cache files. If the database comes from a Mango version older than 0.27, start it once with Mango 0.27 first.

Optional YAML configuration: `~/.config/mango/config.yml`. Override its path with `CONFIG_PATH` or `-c PATH`; YAML values override uppercase environment variables, which override the defaults. The default library path is `~/mango/library`.

Behind a reverse proxy, pass on the `Host` header and set `X-Forwarded-Proto`; Mango refuses changes that seem to come from another site. If the proxy logs users in (`auth_proxy_header_name`), also set `auth_proxy_addresses` to its address or range, for example `172.18.0.0/16`. See [SECURITY.md](SECURITY.md).

## License

MIT. Based on [Mango](https://github.com/getmango/Mango) by hkalexling.
