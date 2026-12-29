#!/bin/sh
# Installs Apex on macOS or Linux, or updates it:
#   curl -fsSL https://shiva.computer/apex/install.sh | sh
set -eu

main() {
  case "$(uname -sm)" in
    Darwin*) build=macos ;;
    "Linux x86_64") build=linux-x64 ;;
    "Linux aarch64") build=linux-arm64 ;;
    *)
      echo "There is no ready-made Apex for $(uname -sm). With Rust, this builds it:" >&2
      echo "  cargo install --git https://github.com/shivajreddy/apex" >&2
      exit 1
      ;;
  esac
  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
  curl -fL --progress-bar -o "$dir/apex.tar.gz" \
    "https://github.com/shivajreddy/apex/releases/latest/download/apex-$build.tar.gz"

  if [ "$build" = macos ]; then
    tar -xzf "$dir/apex.tar.gz" -C /Applications
    # macOS does not start an app anew that it has not seen end yet.
    if pkill -x apex; then sleep 1; fi
    open /Applications/Apex.app
    echo "Apex is installed, and in the menu bar. Option+Space shows it."
  else
    mkdir -p ~/.local/bin
    tar -xzf "$dir/apex.tar.gz" -C ~/.local/bin apex
    if pgrep -x apex > /dev/null; then
      echo 'Apex is updated. Pick "Apex: Restart" in it to use the new version.'
    else
      echo "Apex is installed. Bind a key to ~/.local/bin/apex in your compositor:"
      echo "  https://github.com/shivajreddy/apex/blob/main/docs/GUIDE.md#linux"
    fi
  fi
}

# At the end, so that a download that broke off does nothing.
main
