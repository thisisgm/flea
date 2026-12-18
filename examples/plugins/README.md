# Plugin examples

These examples use Flea plugin protocol version 1. See
[PLUGINS.md](../../PLUGINS.md) for the manifest reference, complete request and
response exchanges, runtime limits and plugin lifecycle. The `shelf` kind is
described there; this directory has no shelf example.

All examples use Python 3 and the standard library. `checksums` requires Python
3.11 or newer for `hashlib.file_digest`. Flea also needs `bwrap` and `prlimit` to
run `torrent-preview` in its preview sandbox.

| Folder | Plugin id | Kind | Executable |
| --- | --- | --- | --- |
| [checksums](checksums) | `example.checksums` | `menu-action` | `plugin.py` |
| [send-target](send-target) | `example.send-target` | `send-target` | `plugin.py` |
| [syncthing](syncthing) | `example.syncthing` | `rail-section` | `bin/run` |
| [virtual-place](virtual-place) | `example.virtual-place` | `place` | `bin/run` |
| [google-drive](google-drive) | `example.google-drive` | `place` | `bin/run` |
| [onedrive](onedrive) | `example.onedrive` | `place` | `bin/run` |
| [dropbox](dropbox) | `example.dropbox` | `place` | `bin/run` |
| [proton-drive](proton-drive) | `example.proton-drive` | `place` | `bin/run` |
| [nextcloud](nextcloud) | `example.nextcloud` | `place` | `bin/run` |
| [icloud-drive](icloud-drive) | `example.icloud-drive` | `place` | `bin/run` |
| [mega](mega) | `example.mega` | `place` | `bin/run` |
| [pcloud](pcloud) | `example.pcloud` | `place` | `bin/run` |
| [box](box) | `example.box` | `place` | `bin/run` |
| [s3-b2](s3-b2) | `example.s3-b2` | `place` | `bin/run` |
| [torrent-preview](torrent-preview) | `example.torrent-preview` | `previewer` | `preview.py` |
| [file-icons](file-icons) | `example.file-icons` | `file-icons` | `plugin.py` |

## Try an example

Run these commands from the repository root, substituting the folder and plugin
id from the table to try a different example:

```sh
flea plugin validate "$PWD/examples/plugins/checksums"
flea plugin add "$PWD/examples/plugins/checksums"
flea plugin enable example.checksums
flea plugin list
```

Validate checks the manifest and executable path without running the plugin.
Add installs a copy of the folder, initially disabled. Enable checks the startup
exchange. Neither validate nor add installs Python or other dependencies.
Contributions are available only while the plugin is enabled and healthy.

To disable or remove the installed copy:

```sh
flea plugin disable example.checksums
flea plugin remove example.checksums
```

Remove also deletes the plugin's saved settings. It leaves the source folder in
this repository unchanged.

## checksums

Select one or more files and choose **Verify Checksum&#8230;** in the file menu. Flea's
input card asks for the expected SHA-256 checksum. The example compares every
selected file with that same checksum and reports progress. All files must match
for success. A mismatch returns an operation error and leaves the plugin
available for another verification.

## send-target

The **Selection Receiver** provider offers **Local Receiver**, which is ready,
and **Offline Receiver**, which is unavailable. Sending to Local Receiver
acknowledges the selected paths and reports progress. This fixture performs no
network transfer or file copy.

## syncthing

The **Syncthing** rail section contains **Photos**, **Notes** and **Music**. Photos
and Notes report `on`; Music reports `off`. The rows point to folders under
`/tmp/flea-example-syncthing`, or under `FLEA_EXAMPLE_FOLDERS` when that environment
variable is set in Flea's environment. Use an absolute path for that variable.
The example returns fixed rows. It does not create the folders, contact
Syncthing or synchronize files.

## virtual-place

The **Example Files** rail row stands under PLUGINS, since its place names no title,
and draws the example's own `mark.svg`. It opens an in-memory place containing a **Photos**
folder and **notes.txt**. Photos initially contains **lake.png**. The example
handles listing, rename, delete, and copying or moving files between folders
inside its own place. It refuses transfers to or from local folders. Operations
change this process's fixture rather than real files. The fixture resets when
Flea starts a new plugin process, including after the 30-second idle stop.

## Cloud drives

Install Python 3.9 or newer and a version of `rclone` that supports your provider.
Run `rclone config`, create a remote and choose the storage type below. Follow
rclone's prompts to sign in. Keep credentials in rclone. Check the type with
`rclone listremotes --long` and try `rclone lsd work:` with your remote's name.

| Sidebar label | Folder | rclone type | Setup |
| --- | --- | --- | --- |
| Google Drive | `google-drive` | `drive` | Sign in with Google. Turn on **Shared with me** in Flea to browse shared items. |
| OneDrive | `onedrive` | `onedrive` | Sign in with Microsoft and select the drive. |
| Dropbox | `dropbox` | `dropbox` | Authorize the Dropbox account in your browser. |
| Proton Drive | `proton-drive` | `protondrive` | Follow the Proton sign-in prompts in rclone. |
| Nextcloud | `nextcloud` | `webdav` | Use the WebDAV URL ending in `/dav/files/USERNAME/` from Files settings, choose Nextcloud and supply an app password. |
| iCloud Drive | `icloud-drive` | `iclouddrive` | Follow rclone's Apple account verification prompts. |
| MEGA | `mega` | `mega` | Configure the MEGA account in rclone. |
| pCloud | `pcloud` | `pcloud` | Authorize the account for your pCloud region. |
| Box | `box` | `box` | Authorize the Box account in your browser. |
| S3 & Backblaze B2 | `s3-b2` | `s3` or `b2` | Choose your S3 provider and region or configure a B2 application key. |

From the repository root, replace `google-drive` with the folder you want.
Each folder installs independently.

```sh
folder=google-drive
flea plugin validate "$PWD/examples/plugins/$folder"
flea plugin add "$PWD/examples/plugins/$folder"
flea plugin enable "example.$folder"
```

In Settings > Plugins, open the provider and set **rclone remote** to a name
such as `work` or `work:`. Leave it blank to use the alphabetically first remote
of a matching type. Nextcloud prefers WebDAV remotes with vendor `nextcloud` or
`owncloud`, then falls back to the first WebDAV remote. Set the name explicitly
if your rclone cannot report the vendor. For S3 & Backblaze B2, leave **Bucket**
blank to browse all buckets, or enter a single bucket name without a path.
A bucket name also works when your account cannot list all buckets.

Open the sidebar row to browse, copy, move, rename or delete real files.
A listing is limited to 10,000 entries and 4 MiB. Duplicate names are omitted
because a path cannot distinguish them. When moving a file to a new local
destination, the plugin keeps both copies if it cannot verify the source
after downloading.

During a mutation, the plugin reports progress every two seconds while rclone
runs. For copy, move and delete, progress renews the 30-second timeout up to
one hour. Rename and list keep their 30-second deadline.

## torrent-preview

The previewer handles `application/x-bittorrent` and returns plain text with the
torrent's name, total file count and size, and up to 200 file entries. It includes
the announce address when present. Flea uses it in the preview column and Quick
Look when no built-in preview handles the file. Each request runs in the preview
sandbox with the selected file available read-only at `/in/file`. The example
reads torrent metadata; it does not download the torrent's contents.

## file-icons

Returns a cached MIME-to-icon mapping so Flea can draw application or custom icons in place of generic file glyphs when
no thumbnail is shown. By default it returns a small deterministic mapping; enable **Use default desktop apps** in
Settings > Plugins to read default application `Icon=` entries from `mimeapps.list`.
