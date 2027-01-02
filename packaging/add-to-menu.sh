#!/usr/bin/env bash
# Put Applause in the desktop's menu, and make it what opens a .applause file.
#
#   ./add-to-menu.sh            for you alone; nothing is written outside your home
#   ./add-to-menu.sh --remove   take it out again
#
# The programs stay where they are, so run it again after moving the folder.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$data/applications/applause-studio.desktop
kind=$data/mime/packages/applause-studio.xml
icon=$data/icons/hicolor/scalable/apps/applause-studio.svg

tell() {
    # What a desktop has not got, it does not need telling.
    if command -v update-mime-database >/dev/null; then update-mime-database "$data/mime"; fi
    if command -v update-desktop-database >/dev/null; then update-desktop-database "$data/applications"; fi
}

if [ "${1:-}" = --remove ]; then
    rm -f "$entry" "$kind" "$icon"
    if [ -d "$data/mime/packages" ]; then tell; fi
    echo "Applause is out of the menu"
    exit
fi

mkdir -p "$(dirname "$entry")" "$(dirname "$kind")" "$(dirname "$icon")"
install -m644 "$here/icon.svg" "$icon"
# A quoted program may have spaces in its path; these four must be escaped there.
program=$(printf '%s' "$here/studio" | sed 's/[\\"`$]/\\\\&/g; s/%/%%/g')
cat >"$entry" <<END
[Desktop Entry]
Type=Application
Name=Applause
GenericName=Digital Audio Workstation
Comment=Record, write and mix music
Exec="$program" %F
Icon=applause-studio
Terminal=false
Categories=AudioVideo;Audio;Midi;Sequencer;Recorder;
MimeType=application/x-applause;audio/midi;audio/x-wav;audio/flac;
StartupWMClass=applause-studio
END
cat >"$kind" <<END
<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-applause">
    <comment>Applause song</comment>
    <glob pattern="*.applause"/>
    <icon name="applause-studio"/>
  </mime-type>
</mime-info>
END
tell
if command -v xdg-mime >/dev/null; then
    xdg-mime default applause-studio.desktop application/x-applause
fi
echo "Applause is in the menu, and opens .applause files"
