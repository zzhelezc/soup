#!/bin/sh
# Builds soup and installs it as soup.app, which Finder's Open With and
# Lightroom Classic's Edit In can open photos with. Installs into
# ~/Applications unless given another folder.
set -eu
cd "$(dirname "$0")/.."

cargo build --release
# The first `version = "…"` line, which may have a comment after it.
version=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -n 1)
if [ -z "$version" ]; then
	echo "error: no version found in Cargo.toml" >&2
	exit 1
fi
app="${1:-$HOME/Applications}/soup.app"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
sed "s/@VERSION@/$version/g" macos/Info.plist > "$app/Contents/Info.plist"
cp target/release/soup "$app/Contents/MacOS/soup"
# Apple silicon runs only signed programs; an ad hoc signature is enough on
# the Mac that built it.
codesign --force --sign - "$app"
# Tells Launch Services about the app now, rather than when Finder next
# notices it, so it is in Open With menus straight away.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"

echo "$app"
