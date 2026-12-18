#!/bin/sh
# Installs SORA PANEL on Debian 13 or Ubuntu 24.04 and starts it with the server.
#   sh install.sh            reachable from the internet, over HTTPS
#   sh install.sh --local    reachable only from this server
# Running it again updates the program. Settings and data stay.
set -eu
cd "$(dirname "$0")"
[ "$(id -u)" = 0 ] || { echo "This needs root. Use: sudo sh install.sh"; exit 1; }
[ "$(uname -m)" = x86_64 ] || { echo "This build is for 64-bit Intel and AMD servers (x86_64)."; exit 1; }
. /etc/os-release
case "$ID" in
  debian) [ "${VERSION_ID:-0}" -ge 13 ] || { echo "Debian 13 or newer is needed."; exit 1; } ;;
  ubuntu) [ "${VERSION_ID%%.*}" -ge 24 ] || { echo "Ubuntu 24.04 or newer is needed."; exit 1; } ;;
  *) echo "SORA PANEL supports Debian 13 and Ubuntu 24.04. This is ${PRETTY_NAME:-unknown}."; exit 1 ;;
esac
if [ -x ./sorapanel ]; then
  bin=./sorapanel
elif [ -f Cargo.toml ] && command -v cargo >/dev/null; then
  cargo build --release
  bin=./target/release/sorapanel
else
  echo "The program file 'sorapanel' is missing next to this script."; exit 1
fi
# The firewall of Linux keeps blocked addresses away. The panel works without it, only slower under attack.
if ! command -v nft >/dev/null && [ ! -x /usr/sbin/nft ]; then
  { apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq nftables; } >/dev/null 2>&1 || echo "nftables could not be installed. Install it later with: apt install nftables"
fi
exec "$bin" service install "$@"
