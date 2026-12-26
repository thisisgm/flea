.pragma library

.import "../../shelf/Model.js" as Shelf
.import "../../shelf/Run.js" as Run
.import "../../shelf/Help.js" as Help
.import "../../shelf/RowActions.js" as RowActions

// Issue 199: recent downloads, hover actions and the in-shelf shortcuts overview. Kept in their own
// library so shelfmodel.js stays under its line budget while the same runner exercises both.
function run(check) {
  check("the hover actions keep their calm order and hide LocalSend when it is not installed",
        RowActions.actions(false).map(function (a) { return a.id }).join("|") + " / "
        + RowActions.actions(true).map(function (a) { return a.id }).join("|"),
        "open|reveal|copy|trash / open|reveal|copy|localsend|trash")
  check("each hover action dispatches its own path",
        ["open", "reveal", "copy", "localsend", "trash"].map(function (a) {
          var plan = RowActions.dispatch(a, "/d/one.txt")
          return plan.kind + ":" + plan.paths.join(",")
        }).join("|"),
        "open:/d/one.txt|reveal:/d/one.txt|clip:/d/one.txt|localsend:/d/one.txt|trash:/d/one.txt")
  check("an unknown hover action does nothing", RowActions.dispatch("delete", "/d/one.txt"), null)
  check("? toggles the shortcuts card and Esc returns to the list",
        Help.toggle(false) + "|" + Help.toggle(true) + "|" + Help.escape(true) + "|" + Help.escape(false),
        "true|false|false|false")
  check("the help key is ? in its key and character forms",
        Help.isShortcut(63, "", false) + "|" + Help.isShortcut(47, "", true)
        + "|" + Help.isShortcut(0, "?", false) + "|" + Help.isShortcut(47, "/", false),
        "true|true|true|false")
  check("the shortcuts card lists the gestures in one calm scannable column",
        Help.rows().length + "|" + Help.rows()[0].keys.join(",") + "|" + Help.rows()[11].keys.join(","),
        "12|j,k|?,Esc")
  check("trashing says how many moved and never claims a failed move",
        Run.trashedText(1) + "|" + Run.trashedText(4) + "|" + Run.trashedText(0)
        + "|" + Run.errorText("flea: Permission denied\n"),
        "Moved 1 item to the Trash|Moved 4 items to the Trash||Permission denied")
  check("a LocalSend flyout says where the files are going",
        Run.flyoutTitle("localsend", 1) + "|" + Run.flyoutTitle("localsend", 4),
        "Send 1 item via LocalSend|Send 4 items via LocalSend")

  check("recent downloads are opt-in and follow the one Show count",
        Shelf.wantsDownloads({ downloads: false, recent: 3 }) + "|"
        + Shelf.wantsDownloads({ downloads: true, recent: 0 }) + "|"
        + Shelf.wantsDownloads({ downloads: true, recent: 3 }) + "|"
        + Shelf.shelfOf('{"shelf":{"downloads":true}}').downloads,
        "false|false|true|true")

  var sections = Shelf.parse('{"items":[{"path":"/p/one"},{"path":"/p/pinned","pinned":true},{"path":"/p/two"}]}')
  var shots = [{ path: "/s/screenshot-a.png", at: 3, recording: false },
               { path: "/v/screenrecording-b.mp4", at: 2, recording: true }]
  var downloads = [{ path: "/d/download.zip", at: 4, recording: false },
                   { path: "/d/clip.mp4", at: 3, recording: true }]
  var withDownloads = Shelf.rows(sections, shots, undefined, downloads)
  check("the newest downloads follow the captures as their own section",
        withDownloads.map(function (r) { return r.section }).join("|"),
        "pile|pile|pinned|capture|capture|download|download")
  check("the Downloads caption sits once above the first download row",
        [Shelf.captionFor(withDownloads, 3), Shelf.captionFor(withDownloads, 4),
         Shelf.captionFor(withDownloads, 5), Shelf.captionFor(withDownloads, 6)].join("|"),
        "Screenshots & recordings||Downloads|")
  check("a download row has no size of its own until one is answered",
        Shelf.sizeText(withDownloads[5]) + "|" + withDownloads[5].name + "|" + withDownloads[6].recording,
        "\u00b7|download.zip|true")
  check("the subset gesture reaches a download too, while the whole pile leaves it out",
        Shelf.actionPaths(Shelf.toggleChosen({}, "/d/download.zip"), withDownloads).join("|") + " / "
        + Shelf.actionPaths({}, withDownloads).join("|") + " / " + Shelf.wholeCount(withDownloads),
        "/d/download.zip / /p/one|/p/two|/p/pinned / 3")
  check("a drag carrying a download is a copy, never a move",
        Shelf.dragMoves(["/d/download.zip"], withDownloads, true)
        + "|" + Shelf.dragMoves(["/p/one"], withDownloads, true), "false|true")
  check("downloads without a Show count are not asked for",
        Shelf.wantsDownloads({ downloads: true, recent: 0 }) + "|"
        + (Shelf.thumbWanted(withDownloads, {}).indexOf("/d/download.zip") >= 0), "false|true")
  check("a stored downloads flag survives shelfOf and defaults off",
        Shelf.shelfOf("").downloads + "|" + Shelf.shelfOf('{"shelf":{"downloads":true}}').downloads,
        "false|true")
}
