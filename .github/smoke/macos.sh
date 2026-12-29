#!/usr/bin/env bash
# Starts apex on this desktop, summons it by its hotkey and uses it, with a
# picture of each step in target/smoke. Fails unless it has the icon of a
# website, and a script it is told to run has run.
set -euo pipefail

apex=$PWD/target/release/apex
out=$PWD/target/smoke
mkdir -p "$out/scripts" "$out/site"
home=$(mktemp -d)
export XDG_CONFIG_HOME=$home/config XDG_STATE_HOME=$home/state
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

trap 'kill $(jobs -p) 2> /dev/null || true' EXIT
echo 'Things to do' > "$home/notes.txt"
open -a TextEdit "$home/notes.txt"
python3 -m http.server 8123 -d "$out/site" 2> /dev/null &
printf 'cargo test --release' | pbcopy
until curl -sf http://localhost:8123/issues > /dev/null; do sleep 0.1; done
"$apex" daemon 2> "$out/apex.log" &
pid=$!
for file in index favicons; do
  for _ in {1..600}; do
    [ -s "$XDG_STATE_HOME/apex/$file.bin" ] && break
    sleep 0.1
  done
done
[ "$(wc -c < "$XDG_STATE_HOME/apex/favicons.bin")" -gt 9000 ]

events() { osascript -e "tell application \"System Events\" to $1"; sleep 0.3; }
shot() { sleep 0.4; screencapture -x "$out/$1.png"; }
# Option and space.
summon() { events 'key code 49 using option down'; sleep 0.3; }
write() { events "keystroke \"$1\""; }
enter() { events 'key code 36'; }
tab() { events 'key code 48'; }
escape() { events 'key code 53'; }

summon; shot summoned
write '12.5 km in mi'; shot calculator; escape
summon; write 'issue'; tab; write 'rust'; shot quicklink; escape; escape
summon; write 'pull'; enter; shot extension; escape; escape
printf 'git push --force-with-lease' | pbcopy; sleep 1
summon; write 'clipboard h'; enter; shot clipboard; escape; escape
summon; write 'switch w'; enter; shot windows; escape; escape
summon; write 'apex set'; enter; shot settings; escape; escape
{
  echo '```text'
  echo "private $(footprint -p "$pid" | sed -n 's/.*Footprint: \([0-9.]* [KM]B\).*/\1/p')"
  echo "binary  $(wc -c < "$apex" | awk '{ printf "%.2f MB", $1 / 1e6 }')"
  echo '```'
} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
summon; write 'leave a'; enter; sleep 1
grep ran "$out/ran.txt"
