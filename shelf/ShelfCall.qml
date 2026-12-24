import QtQuick
import Quickshell.Io

// One `flea shelf` run whose answer is whole: the exit and the text of each stream arrive in no fixed
// order, so nothing is said until the last of them is in.
Process {
  id: call

  // How many parts end a run: the exit and the collected streams. A caller that reads stdout line by
  // line as it comes replaces that stream and counts one fewer.
  property int parts: 3
  property int waiting: 0
  readonly property bool busy: call.waiting > 0
  property int code: -1
  property string out: ""
  property string err: ""
  signal answered(int code, string out, string err)

  function ask(argv) {
    if (call.busy) {
      return false
    }
    call.code = -1
    call.out = ""
    call.err = ""
    call.waiting = call.parts
    call.command = argv
    call.running = true
    return true
  }

  function landed() {
    call.waiting -= 1
    if (call.waiting === 0) {
      call.answered(call.code, call.out, call.err)
    }
  }

  running: false
  stdout: StdioCollector {
    waitForEnd: true
    onStreamFinished: {
      call.out = text
      call.landed()
    }
  }
  stderr: StdioCollector {
    waitForEnd: true
    onStreamFinished: {
      call.err = text
      call.landed()
    }
  }
  onExited: function (code) {
    call.code = code
    call.landed()
  }
  // A flea that cannot start raises no exit and closes no stream, so the run ends here as a failure.
  onRunningChanged: {
    if (!call.running && call.waiting === call.parts) {
      call.waiting = 0
      call.answered(-1, "", "")
    }
  }
}
