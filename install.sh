#!/bin/sh
# Install sciencestack from GitHub Releases.
#
#   curl -fsSL https://raw.githubusercontent.com/gi-dellav/sciencestack/main/install.sh | sh
#
# Env: SCIENCESTACK_VERSION (default: latest), SCIENCESTACK_INSTALL_DIR
# (default: /usr/local/bin, or ~/.local/bin when that is not writable).
set -eu

repo=gi-dellav/sciencestack
bin=sciencestack
version=${SCIENCESTACK_VERSION:-latest}

case $(uname -s) in
    Linux) os=unknown-linux-musl ;;
    Darwin) os=apple-darwin ;;
    *)
        echo "unsupported OS: $(uname -s)" >&2
        exit 1
        ;;
esac

case $(uname -m) in
    x86_64 | amd64) arch=x86_64 ;;
    arm64 | aarch64) arch=aarch64 ;;
    *)
        echo "unsupported architecture: $(uname -m)" >&2
        exit 1
        ;;
esac

target=$arch-$os

if [ "$version" = latest ]; then
    version=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest" | sed 's|.*/||')
    if [ -z "$version" ]; then
        echo "could not resolve the latest release" >&2
        exit 1
    fi
fi

url="https://github.com/$repo/releases/download/$version/$bin-$target.tar.gz"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

echo "downloading $url"
curl -fsSL "$url" | tar -xz -C "$dir"

dest=${SCIENCESTACK_INSTALL_DIR:-/usr/local/bin}
if [ ! -d "$dest" ] || [ ! -w "$dest" ]; then
    dest=$HOME/.local/bin
    mkdir -p "$dest"
fi

install -m 755 "$dir/$bin" "$dest/$bin"
echo "installed $version to $dest/$bin"
case :$PATH: in
    *:$dest:*) ;;
    *) echo "add $dest to your PATH to run $bin" ;;
esac
