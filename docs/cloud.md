# Cloud browser

Open a configured iCloud or Google Drive location or press **Ctrl+Shift+U**.
The browser shows the last complete listing immediately and asks the mount
for changes in the background. The timestamp records the last successful
listing through rclone, which may itself use cached data. A mounted drive
does not guarantee an internet connection.

- Select a folder for a preview of up to 20 children. Right or Enter opens
  it. Left goes up. F5 asks for another scan. Escape leaves search,
  activity or the browser. **Live folder** opens the normal file manager
  for operations such as drag and drop, renaming or deleting.
- Use **Ctrl+F** or **/** to search indexed names under the current folder.
  Unvisited folders appear as the background index learns about them.
  A partial or failed scan keeps the previous listing. The list is paged
  in groups of 100. Thumbnail previews reuse the local desktop cache.
- **Open** uses a saved read-only copy if one exists. If it says **Older
  copy**, use **Download** to refresh it. Pin files or entire folders
  before disconnecting. Wait for pinning to finish. Removing local copies
  never deletes remote files. Clearing the index keeps copies and drafts
  on disk but requires rescanning to browse those paths again.
- **Edit copy** creates a writable draft. Save in your editor before
  publishing. Publishing queues a uniquely named sibling. A changed
  modification time warns of a conflict. The original remains in place.
- **Upload** stages a local file, even offline. Keep Flea's cloud browser
  running or reopen it to drain the queue. An existing name on the mount
  blocks the write. Use **Activity** to inspect transfers on both drives.
  Pause, resume, cancel and retry apply to Flea jobs while Flea owns them.
  Once handed to rclone, a staged file can still be waiting for upload.
  Recent events depend on the running processes and are not an audit log.
- **Reconnect** launches the system cloud helper in a terminal.
  Provider verification can still be required.

## Linux configuration

Set FLEA_CLOUD_ROOT to the parent of Apple and Google and FLEA_CLOUD_WORKER
to an executable that runs cloud/worker.py with Python 3. Mount with
rclone device names iCloud and Google Drive respectively. For telemetry
use rclone RC sockets under the private user runtime directory at
flea-cloud-apple/rc.sock and flea-cloud-google/rc.sock. The browser
continues without RC. It uses zenity for the file chooser, xdg-open for
documents and xdg-terminal-exec for reconnecting.

The Omarchnix timer calls the worker with --index on AC power. Each run
checks for full, unmetered connectivity and scans the root plus up to
12 folders per drive. It refreshes up to 128 MiB of pins per drive.
Refresh larger files manually. Copies consume local storage until removed.

Private metadata, downloads and staged uploads are under
$XDG_DATA_HOME/flea/cloud and editable files under $XDG_DATA_HOME/flea/drafts
(default ~/.local/share). These files are local and unencrypted. Use
cloud setup when changing accounts. It rotates the account marker in
$XDG_STATE_HOME/flea. Reconnect is for the same account only. Manually
replacing rclone credentials does not rotate this marker and risks mixing
old listings or queued uploads with a different account.

Run the worker tests with `python3 -B -m unittest discover -s cloud`.
Run `python3 -B cloud/integration.py` on Linux with rclone and FUSE to test
a temporary local mount, uploads, disconnection and warm navigation.
