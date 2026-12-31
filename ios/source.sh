#!/usr/bin/env bash
# Prints the app source for one release, which LiveContainer, SideStore and AltStore read.
# Usage: source.sh VERSION DOWNLOAD_URL IPA NOTES
# Format: https://faq.altstore.io/developers/make-a-source
set -euo pipefail
raw=https://raw.githubusercontent.com/PhilipHsu609/Mango-Rust/main
jq -n --arg version "$1" --arg url "$2" --argjson size "$(wc -c < "$3")" --rawfile notes "$4" \
  --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --arg icon "$raw/ios/Mango/Assets.xcassets/AppIcon.appiconset/icon.png" '{
  name: "Mango",
  identifier: "io.github.philiphsu609.mango.source",
  website: "https://github.com/PhilipHsu609/Mango-Rust",
  iconURL: $icon,
  tintColor: "#cba6f7",
  apps: [{
    name: "Mango",
    bundleIdentifier: "io.github.philiphsu609.mango",
    developerName: "PhilipHsu609",
    subtitle: "Reads manga from your own Mango server.",
    localizedDescription: "Reads manga from your own Mango-Rust server, also without a connection. Needs iOS 26 and a server of version 0.2.26 or later.",
    iconURL: $icon,
    tintColor: "#cba6f7",
    category: "entertainment",
    versions: [{
      version: $version,
      date: $date,
      localizedDescription: ($notes | rtrimstr("\n")),
      downloadURL: $url,
      size: $size,
      minOSVersion: "26.0"
    }],
    appPermissions: {
      entitlements: [],
      privacy: { NSLocalNetworkUsageDescription: "Connects to your Mango server at home." }
    }
  }],
  news: []
}'
