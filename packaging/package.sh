#!/bin/sh
# Builds one binary for Apple silicon and Intel, and the Homebrew formula for it.
# Usage: packaging/package.sh <owner/repo>. Results go to target/dist/.
set -eu
repo=$1
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=kwad-$version-macos-universal
dist=target/dist
url=${DOWNLOAD_URL:-https://github.com/$repo/releases/download/v$version/$name.tar.gz}

export MACOSX_DEPLOYMENT_TARGET=11.0
# Keeps the name of whoever builds this out of the binary.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
for arch in aarch64 x86_64; do
    cargo build --release --locked --target "$arch-apple-darwin"
done

rm -rf "$dist"
mkdir -p "$dist/$name"
lipo -create -output "$dist/$name/kwad" target/*-apple-darwin/release/kwad
# Apple silicon refuses to run unsigned code; `-` signs without a certificate.
codesign --force --sign - "$dist/$name/kwad"
cp LICENSE README.md "$dist/$name/"
tar -czf "$dist/$name.tar.gz" -C "$dist" "$name"
rm -r "${dist:?}/$name"

sha256=$(shasum -a 256 "$dist/$name.tar.gz" | cut -d ' ' -f 1)
sed -e "s|@REPO@|$repo|" -e "s|@URL@|$url|" -e "s|@VERSION@|$version|" \
    -e "s|@SHA256@|$sha256|" packaging/kwad.rb.in > "$dist/kwad.rb"
ls -l "$dist"
