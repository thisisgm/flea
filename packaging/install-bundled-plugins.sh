#!/bin/sh
# Stage the same plugin files and modes in source installs and release archives.
set -eu
source_dir=$1
destination=$2

icons="$source_dir/file-icons"
install -Dm644 "$icons/manifest.json" "$icons/desktop.py" "$icons/iconsets.py" \
  "$icons/papercraft.py" "$icons/safeio.py" "$icons/tint.py" -t "$destination/file-icons"
install -Dm755 "$icons/plugin.py" "$destination/file-icons/plugin.py"

# Dropbox ships as a built-in; its rclone example is opt-in.
for provider in box google-drive icloud-drive mega nextcloud onedrive pcloud proton-drive s3-b2; do
  install -Dm644 "$source_dir/$provider/manifest.json" "$source_dir/$provider/mark.svg" \
    -t "$destination/$provider"
  install -Dm755 "$source_dir/$provider/bin/run" "$destination/$provider/bin/run"
done
