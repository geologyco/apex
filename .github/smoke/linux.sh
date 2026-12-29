#!/usr/bin/env bash
# Starts apex in a compositor with no screen, summons it and uses it, with a
# picture of each step in target/smoke. Fails unless it has the icon of a
# website, and a script it is told to run has run.
set -euo pipefail

apex=$PWD/target/release/apex
out=$PWD/target/smoke
mkdir -p "$out/scripts" "$out/site"
home=$(mktemp -d)
export XDG_RUNTIME_DIR=$home/run XDG_CONFIG_HOME=$home/config XDG_STATE_HOME=$home/state
mkdir -m 700 "$XDG_RUNTIME_DIR"
mkdir -p "$XDG_CONFIG_HOME/apex"

echo "echo ran > '$out/ran.txt'" > "$out/scripts/leave a mark.sh"
cat > "$out/scripts/pull requests.sh" <<'LIST'
# apex: list
printf 'Draw only what changed\t#41 by ada\thttps://example.com/41\n'
printf 'Keep icons on disk\t#38 by lin\thttps://example.com/38\n'
printf 'Ask before restarting\t#35 by sam\thttps://example.com/35\n'
LIST
cat > "$XDG_CONFIG_HOME/apex/config.toml" <<TOML
[plugins]
clipboard = true
[scripts]
1 = '$out/scripts'
[quicklinks.site]
name = 'Issue Tracker'
link = 'http://localhost:8123/issues?q={query}'
TOML
echo '<!doctype html><link rel="icon" href="drawn.svg">' > "$out/site/issues"
echo '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><circle cx="4" cy="4" r="4" fill="#e5484d"/><circle cx="4" cy="4" r="1.6" fill="#fff"/></svg>' > "$out/site/drawn.svg"

export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
cat > "$home/sway" <<'SWAY'
output * resolution 1500x1000 scale 1.5 background #6d7fa3 solid_color
default_border none
SWAY
sway -c "$home/sway" 2> "$out/sway.log" &
trap 'kill $(jobs -p) 2> /dev/null || true' EXIT
until compgen -G "$XDG_RUNTIME_DIR/sway-ipc.*.sock" > /dev/null; do sleep 0.1; done
sleep 1
export WAYLAND_DISPLAY=wayland-1 XDG_CURRENT_DESKTOP=sway
SWAYSOCK=$(compgen -G "$XDG_RUNTIME_DIR/sway-ipc.*.sock")
export SWAYSOCK

# A keyboard that stays: without any, no window keeps the focus.
wtype -s 600000 &
foot --title 'notes.md' sleep 600 2> /dev/null &
python3 -m http.server 8123 -d "$out/site" 2> /dev/null &
printf 'cargo test --release' | wl-copy
until curl -sf http://localhost:8123/issues > /dev/null; do sleep 0.1; done
"$apex" daemon 2> "$out/apex.log" &
for file in index favicons; do
  timeout 60 sh -c "until [ -s '$XDG_STATE_HOME/apex/$file.bin' ]; do sleep 0.1; done"
done
[ "$(stat -c %s "$XDG_STATE_HOME/apex/favicons.bin")" -gt 10000 ]

shot() { sleep 0.4; grim "$out/$1.png"; }
summon() { "$apex"; sleep 0.3; }
key() { for k in "$@"; do wtype -k "$k"; sleep 0.1; done; }
# A key at a time: each has to be there before the next frame.
write() { wtype -d 15 "$1"; sleep 0.2; }

summon; shot summoned
write '12.5 km in mi'; shot calculator; key Escape
summon; write 'issue'; key Tab; write 'rust'; shot quicklink; key Escape Escape
summon; write 'pull'; key Return; shot extension; key Escape Escape
printf 'git push --force-with-lease' | wl-copy; sleep 0.3
summon; write 'clipboard h'; key Return; shot clipboard; key Escape Escape
summon; write 'switch w'; key Return; shot windows; key Escape Escape
summon; write 'apex set'; key Return; shot settings; key Escape Escape
pid=$(pgrep -f "$apex daemon")
{
  echo '```text'
  echo "private $(awk '/^Private/ { kb += $2 } END { printf "%.1f MB", kb / 1024 }' "/proc/$pid/smaps_rollup")"
  echo "binary  $(stat -c %s "$apex" | awk '{ printf "%.2f MB", $1 / 1e6 }')"
  echo '```'
} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
summon; write 'leave a'; key Return; sleep 1
grep ran "$out/ran.txt"
