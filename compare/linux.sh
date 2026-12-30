#!/usr/bin/env bash
# Measures Apex and Switchblade on Linux: see README.md. Raycast has no Linux
# version.
#
# It installs what it needs, so it is for a machine that is thrown away. To
# measure a build of Apex instead of the latest release, set APEX to it.
set -euo pipefail

out=$PWD/target/compare
mkdir -p "$out" ~/.config/switchblade
sudo apt-get update -qq
sudo apt-get install -y -qq --no-install-recommends sway swaybg grim wtype librsvg2-2 libvulkan1 mesa-vulkan-drivers > /dev/null

if [ -z "${APEX:-}" ]; then
  APEX=$out/apex
  curl -fsSL https://github.com/shivajreddy/apex/releases/latest/download/apex-linux-x64.tar.gz | tar -xzC "$out" apex
  version=$(gh release view -R shivajreddy/apex --json tagName --jq .tagName)
else
  version=$(git describe --tags --always)
fi
gh release download -R anomalyco/switchblade -p '*-linux-x64' -O "$out/switchblade" --clobber
chmod +x "$out/switchblade"
rival=$(gh release view -R anomalyco/switchblade --json tagName --jq .tagName)
# Past its welcome.
printf '# switchblade-overrides v2\nW\t1\n' > ~/.config/switchblade/overrides.tsv

# A desktop with no screen, that would show a thousand pictures a second.
XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR XDG_CURRENT_DESKTOP=sway
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
cat > "$out/sway" <<'SWAY'
output * mode --custom 1500x1000@1000Hz
output * background #6d7fa3 solid_color
default_border none
SWAY
sway -c "$out/sway" 2> "$out/sway.log" &
trap 'kill $(jobs -p) 2> /dev/null || true' EXIT
until compgen -G "$XDG_RUNTIME_DIR/wayland-?" > /dev/null; do sleep 0.1; done
sleep 1
export WAYLAND_DISPLAY=wayland-1
# A keyboard that stays: without any, no window keeps the focus.
wtype -s 6000000 &

python3 compare/linux.py "$APEX" "$version" "$out/switchblade" "$rival" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
