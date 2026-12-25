.pragma library

.import "../../shelf/Model.js" as Shelf
.import "../../shelf/Run.js" as Run
.import "../../shelf/RowActions.js" as RowActions
.import "../../shelf/Exact.js" as Exact
.import "../../shelf/Rows.js" as Rows
.import "../../shelf/Listed.js" as Listed

// Issue 199, the review's findings: what the strip acts on, one path per file, LocalSend's own answers,
// names that are not UTF-8 and a list that only changes when it has.
function run(check) {
  var pile = Shelf.parse('{"items":[{"path":"/p/one"},{"path":"/d/both"},{"path":"/p/pinned","pinned":true}]}')
  var rows = Shelf.rows(pile, [], undefined, [{ path: "/d/both", at: 4 }, { path: "/d/other", at: 3 }])
  var none = Shelf.chosenPaths({}, rows)
  check("with nothing marked the strip's Trash and Reveal take the cursor's row, never the pile",
        RowActions.stripPaths("trash", none, rows[4]).join("|") + " / " + RowActions.stripPaths("reveal", none, rows[4]).join("|"),
        "/d/other / /d/other")
  check("and with no cursor either there is nothing to take",
        RowActions.stripPaths("trash", none, undefined).length + "|" + RowActions.stripPaths("reveal", none, undefined).length, "0|0")
  check("marked rows are what Trash takes, while Reveal stays with the cursor",
        RowActions.stripPaths("trash", ["/p/one", "/d/other"], rows[2]).join("|") + " / "
        + RowActions.stripPaths("reveal", ["/p/one", "/d/other"], rows[2]).join("|") + " / "
        + RowActions.stripPaths("reveal", ["/p/one", "/d/other"], undefined).join("|"),
        "/p/one|/d/other / /p/pinned / /p/one")

  var both = Shelf.toggleChosen({}, "/d/both")
  check("a download that is also on the shelf is drawn twice and acted on once",
        rows.filter(function (r) { return r.path === "/d/both" }).length + "|"
        + Shelf.actionPaths(both, rows).join(",") + "|" + Shelf.carryPaths(both, rows, 0).join(","),
        "2|/d/both|/d/both")

  var twins = Run.devices("192.0.2.7\tTwin\n192.0.2.8\tTwin\n192.0.2.9\tPhone\nnot a device\n")
  check("two devices with one name are told apart by address, and one alone is just its name",
        twins.map(function (d) { return d.address + "=" + d.name + "=" + d.label }).join("|"),
        "192.0.2.7=Twin=Twin (192.0.2.7)|192.0.2.8=Twin=Twin (192.0.2.8)|192.0.2.9=Phone=Phone")
  check("the flyout says looking, then why, and only then nobody",
        [Run.emptyText("localsend", true, ""), Run.emptyText("localsend", false, "LocalSend is open"),
         Run.emptyText("localsend", false, ""), Run.emptyText("send", true, "")].join("|"),
        "Looking for LocalSend devices|LocalSend is open|No LocalSend devices found|Nothing to send to from this computer")
  var sending = Run.sampled(Run.idle(), '{"t":"sendstarted","n":2}', "Twin")
  check("a send runs in the card with esc to cancel it",
        sending.running + "|" + Run.runText(sending) + "|" + Run.runFooter(sending),
        "true|Sending 2 items to Twin|Sending 2 items to Twin \u00b7 esc cancels")
  check("and one item is one item", Run.runText(Run.sampled(Run.idle(), '{"t":"sendstarted","n":1}', "Twin")), "Sending 1 item to Twin")

  var exact = "/d/col\ufffd\u0000636f6cff"
  check("a name that is not UTF-8 is drawn without its exact tail",
        Shelf.leaf(exact) + "|" + Exact.shown(exact + "/in.txt") + "|" + Shelf.isRecording("/d/a\ufffd.mp4\u000061ff2e6d7034"),
        "col\ufffd|/d/col\ufffd/in.txt|true")
  check("and crosses to flea as its bytes, because an argument is cut at a NUL",
        Exact.args([exact, "/d/plain 100%.txt"]).join("|"), "file:///d/%63%6f%6c%ff|/d/plain 100%.txt")
  check("a drag offers the same bytes, and an ordinary name as it always was",
        Shelf.uriPath(exact) + "|" + Shelf.uriPath("/d/a #1?.txt"), "/d/%63%6f%6c%ff|/d/a%20%231%3F.txt")

  var answer = "9 /d/b\n8 /d/a\n"
  check("the same listing read twice is the same listing",
        Rows.same(Shelf.parseCaptures(answer), Shelf.parseCaptures(answer)) + "|"
        + Rows.same(Shelf.parseCaptures(answer), Shelf.parseCaptures("9 /d/b\n")), "true|false")
  var sized = Shelf.sizedRows(rows, { "/d/other": { bytes: 4, partial: false } })
  check("a size that arrives moves no row, and a row that leaves does",
        (Rows.order(rows) === Rows.order(sized)) + "|" + (Rows.order(rows) === Rows.order(rows.slice(1))), "true|false")

  // A listing says which file each row was, and Trash is asked for that one.
  var listed = Shelf.parseCaptures("9 66306:131:32768:1766604000:12 /d/a b.zip\n8 66306:132:32768 /d/c\n7 none /d/gone\n6 /d/plain 1:2:3 x\n")
  check("a listing line carries an identity between its time and its path, or none at all",
        listed.map(function (f) { return f.identity + "=" + f.path }).join("|"),
        "66306:131:32768:1766604000:12=/d/a b.zip|66306:132:32768=/d/c|none=/d/gone|=/d/plain 1:2:3 x")
  var drawn = Shelf.rows(pile, [], undefined, [{ path: "/d/both", at: 4, identity: "1:2:3" }, { path: "/d/other", at: 3, identity: "4:5:6" }])
  check("only the pile's own rows are asked for, one path each", Listed.unknown(drawn).join("|"), "/p/one|/d/both|/p/pinned")
  var held = Listed.answers(["/p/one", "/d/both", "/p/pinned"], "7:8:9\n1:9:3\n")
  check("answers go by the order asked, and a row without one is refused rather than taken by path",
        [held["/p/one"], held["/d/both"], held["/p/pinned"]].join("|"), "7:8:9|1:9:3|none")
  check("each path is trashed behind the identity its first row was listed with",
        Listed.trashArgs(["/d/both", "/d/other", "/p/new"], drawn, held).join(" "),
        "--listed 1:9:3 /d/both 4:5:6 /d/other none /p/new")

  // The cursor is on a file, whatever its row's number does.
  var newer = Shelf.rows(pile, [], undefined, [{ path: "/d/new", at: 9 }, { path: "/d/both", at: 4 }, { path: "/d/other", at: 3 }])
  var gone = newer.filter(function (r) { return r.path !== "/d/other" })
  check("a newer download moves the cursor's number and never its file, and a file that is gone has no neighbor",
        [Rows.cursorAt(newer, rows[4], ""), Rows.cursorAt(newer, rows[3], ""), Rows.cursorAt(newer, rows[1], ""),
         Rows.cursorAt(gone, rows[4], ""), Rows.cursorAt(newer, null, "")].join("|"), "5|4|1|-1|-1")
  check("a pin or a removal sends the cursor to the file it named",
        [Rows.cursorAt(newer, rows[0], "/p/pinned"), Rows.cursorAt(newer, rows[0], "/p/gone"),
         Rows.beside(rows, 0), Rows.beside(rows, 4), Rows.beside(rows.slice(0, 1), 0)].join("|"), "2|0|/d/both|/d/both|")
  var pinOnly = Shelf.rows(Shelf.parse('{"items":[{"path":"/p/pin","pinned":true}]}'), [])
  var pinShifted = Shelf.rows(Shelf.parse('{"items":[{"path":"/p/new"},{"path":"/p/pin","pinned":true}]}'), [])
  var capOne = Shelf.rows(Shelf.empty(), [{ path: "/c/shot1.png", at: 1 }])
  var capNext = Shelf.rows(Shelf.empty(), [{ path: "/c/shot2.png", at: 2 }])
  check("an engaged row 0 pin follows its file down and a replaced Show=1 capture clears the cursor",
        [Rows.cursorAt(pinShifted, pinOnly[0], ""), Rows.cursorAt(capNext, capOne[0], "")].join("|"), "1|-1")
}
