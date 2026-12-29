#!/usr/bin/env bash
# Builds Apex.app for every Mac, and packs it as dist/apex-macos.tar.gz.
set -euo pipefail

targets=(aarch64-apple-darwin x86_64-apple-darwin)
rustup target add "${targets[@]}"
for target in "${targets[@]}"; do
  cargo build --locked --release --target "$target"
done

app=target/release/Apex.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
lipo -create -output "$app/Contents/MacOS/apex" target/{aarch64,x86_64}-apple-darwin/release/apex
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sed "s/VERSION/$version/" assets/Info.plist > "$app/Contents/Info.plist"
cp assets/apex.icns "$app/Contents/Resources"

# By nobody in particular, which is what Macs with Apple's own chips ask for.
codesign --force --sign - "$app"
# Not as a .zip: read from a pipe, as when installing with curl, one does not
# say what in it can be run.
COPYFILE_DISABLE=1 tar -czf dist/apex-macos.tar.gz -C target/release Apex.app
