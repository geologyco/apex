#!/usr/bin/env bash
# Measures Apex, Switchblade and Raycast on macOS: see README.md.
#
# It installs all three, so it is for a machine that is thrown away. To measure
# a build of Apex instead of the latest release, set APEX to its app.
set -euo pipefail

out=$PWD/target/compare
mkdir -p "$out" ~/.config/switchblade
# Past its welcome, and with the hotkey that Apex has.
printf '# switchblade-overrides v2\nK\topt+space\nW\t1\n' > ~/.config/switchblade/overrides.tsv
# Or an older Raycast comes, which updates itself while it is measured.
brew update --quiet
brew install --quiet --cask raycast
gh release download -R anomalyco/switchblade -p '*-macos-arm64.zip' -O "$out/switchblade.zip" --clobber
ditto -xk "$out/switchblade.zip" /Applications
if [ -z "${APEX:-}" ]; then
  curl -fsSL https://geolo.gy/apex/install.sh | sh
  pkill -x apex || true
else
  cp -R "$APEX" /Applications/Apex.app
fi
# Or macOS asks whether to open them.
xattr -dr com.apple.quarantine /Applications/{Apex,Switchblade,Raycast}.app 2> /dev/null || true

swiftc -O compare/macos.swift -o "$out/measure"
"$out/measure" "$out" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
