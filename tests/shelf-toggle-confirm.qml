import QtQuick
import "shelf" as Shelf

// Real FileView regression suite for SummonConfirm queued, re-entrant, FileNotFound, empty-path, and teardown paths.
Item {
  id: probe
  visible: false

  property var host
  readonly property string baseDir: host ? host.summonDir : ""
  readonly property string docPath: probe.baseDir + "/confirm-doc.json"
  readonly property string missingSamePath: probe.baseDir + "/confirm-missing-same.json"
  readonly property string missingSwitchPath: probe.baseDir + "/confirm-missing-switch.json"

  property var events: []
  property bool reenterBusyAfter: false
  property bool reenterCoalBusyAfter: false
  property int reenterTarget: 0
  property int reenterCoalA: 0
  property int reenterCoalB: 0
  property int destroyEvents: 0

  function clearEvents() { probe.events = [] }
  function lastEvent() { return probe.events.length > 0 ? probe.events[probe.events.length - 1] : null }
  function hasId(id) {
    for (var i = 0; i < probe.events.length; i++) if (probe.events[i].id === id) return true
    return false
  }
  function eventIds() {
    var out = []
    for (var i = 0; i < probe.events.length; i++) out.push(probe.events[i].id)
    return out.join(",")
  }

  Shelf.SummonConfirm {
    id: confirmMain
    path: probe.docPath
    onFinished: function (id, kind, text) {
      probe.events = probe.events.concat([{ id: id, kind: kind, text: String(text).trim(), busy: confirmMain.busy }])
      if (probe.reenterTarget > 0 && id === 7) {
        var next = probe.reenterTarget
        probe.reenterTarget = 0
        confirmMain.request(next)
        probe.reenterBusyAfter = confirmMain.busy
      } else if (probe.reenterCoalA > 0 && id === 10) {
        var a = probe.reenterCoalA
        var b = probe.reenterCoalB
        probe.reenterCoalA = 0
        probe.reenterCoalB = 0
        confirmMain.request(a)
        confirmMain.request(b)
        probe.reenterCoalBusyAfter = confirmMain.busy
      }
    }
  }

  Shelf.SummonConfirm {
    id: confirmMissing
    path: probe.missingSamePath
    onFinished: function (id, kind, text) {
      probe.events = probe.events.concat([{ id: id, kind: kind, text: String(text).trim(), busy: confirmMissing.busy }])
    }
  }

  Shelf.SummonConfirm {
    id: confirmSwitch
    path: probe.missingSwitchPath
    onFinished: function (id, kind, text) {
      probe.events = probe.events.concat([{ id: id, kind: kind, text: String(text).trim(), busy: confirmSwitch.busy }])
    }
  }

  Shelf.SummonConfirm {
    id: confirmEmpty
    path: probe.docPath
    onFinished: function (id, kind, text) {
      probe.events = probe.events.concat([{ id: id, kind: kind, text: String(text).trim(), busy: confirmEmpty.busy }])
    }
  }

  Loader {
    id: destroyLoader
    active: false
    sourceComponent: Shelf.SummonConfirm {
      path: probe.docPath
      onFinished: probe.destroyEvents += 1
    }
  }

  function advance() {
    if (!host) return
    var s = host.step
    if (s === 0) {
      host.nextStep(1, function () { host.writeAtomic(probe.docPath, '{"summon":10,"epoch":"c1"}') })
    } else if (s === 1) {
      if (!host.ready("confirm write 10", true, 50)) return
      probe.clearEvents()
      confirmMain.request(1)
      var b1 = confirmMain.busy
      confirmMain.request(2)
      confirmMain.request(3)
      if (!b1 || !confirmMain.busy) {
        host.log("FAIL confirm overlapping busy flag was not set")
        host.finish()
        return
      }
      host.nextStep(2, null)
    } else if (s === 2) {
      if (!host.ready("confirm queued 1->2->3", probe.hasId(3) && !confirmMain.busy, 150)) return
      var ev2 = probe.lastEvent()
      host.check("overlapping queued read coalesces 1->2->3 with fresh JSON and clears busy",
                 probe.eventIds() + "|" + ev2.kind + "|" + ev2.text + "|" + ev2.busy + "|" + confirmMain.busy,
                 '3|ok|{"summon":10,"epoch":"c1"}|false|false')
      host.nextStep(3, function () { host.writeAtomic(probe.docPath, '{"summon":11,"epoch":"c1"}') })
    } else if (s === 3) {
      if (!host.ready("confirm write 11", true, 50)) return
      probe.clearEvents()
      confirmMain.request(4)
      confirmMain.request(5)
      confirmMain.request(6)
      host.nextStep(4, null)
    } else if (s === 4) {
      if (!host.ready("confirm reload 4->5->6", probe.hasId(6) && !confirmMain.busy, 150)) return
      var ev4 = probe.lastEvent()
      host.check("reloaded overlapping queued read after disk update returns fresh JSON 11 and clears busy",
                 probe.eventIds() + "|" + ev4.kind + "|" + ev4.text + "|" + ev4.busy + "|" + confirmMain.busy,
                 '6|ok|{"summon":11,"epoch":"c1"}|false|false')
      host.nextStep(5, function () { host.writeAtomic(probe.docPath, '{"summon":12,"epoch":"c1"}') })
    } else if (s === 5) {
      if (!host.ready("confirm write 12", true, 50)) return
      probe.clearEvents()
      probe.reenterBusyAfter = false
      probe.reenterTarget = 8
      confirmMain.request(7)
      host.nextStep(6, null)
    } else if (s === 6) {
      if (!host.ready("confirm re-entrant 7->8", probe.hasId(8) && !confirmMain.busy, 150)) return
      var ev6 = probe.lastEvent()
      host.check("re-entrant request from finished completes on same path and clears busy",
                 probe.eventIds() + "|" + probe.reenterBusyAfter + "|" + ev6.kind + "|" + ev6.text + "|" + ev6.busy + "|" + confirmMain.busy,
                 '7,8|true|ok|{"summon":12,"epoch":"c1"}|false|false')
      probe.clearEvents()
      probe.reenterCoalBusyAfter = false
      probe.reenterCoalA = 11
      probe.reenterCoalB = 12
      confirmMain.request(10)
      host.nextStep(7, null)
    } else if (s === 7) {
      if (!host.ready("confirm re-entrant coalesced 10->11,12", probe.hasId(12) && !confirmMain.busy, 150)) return
      var ev7 = probe.lastEvent()
      host.check("re-entrant coalesced requests from finished run only latest id and clear busy",
                 probe.eventIds() + "|" + probe.reenterCoalBusyAfter + "|" + ev7.kind + "|" + ev7.text + "|" + ev7.busy + "|" + confirmMain.busy,
                 '10,12|true|ok|{"summon":12,"epoch":"c1"}|false|false')
      probe.clearEvents()
      confirmMissing.request(20)
      confirmMissing.request(21)
      host.nextStep(8, null)
    } else if (s === 8) {
      if (!host.ready("confirm missing queued 20->21", probe.hasId(21) && !confirmMissing.busy, 150)) return
      var ev8 = probe.lastEvent()
      host.check("queued read after FileNotFound on same missing path completes and clears busy",
                 probe.eventIds() + "|" + ev8.kind + "|" + ev8.busy + "|" + confirmMissing.busy,
                 "21|missing|false|false")
      probe.clearEvents()
      confirmSwitch.request(30)
      confirmSwitch.path = probe.docPath
      confirmSwitch.request(31)
      host.nextStep(9, null)
    } else if (s === 9) {
      if (!host.ready("confirm missing switch 30->31", probe.hasId(31) && !confirmSwitch.busy, 150)) return
      var ev9 = probe.lastEvent()
      host.check("queued read after FileNotFound to existing file resolves ok with fresh JSON and clears busy",
                 probe.eventIds() + "|" + ev9.kind + "|" + ev9.text + "|" + ev9.busy + "|" + confirmSwitch.busy,
                 '31|ok|{"summon":12,"epoch":"c1"}|false|false')
      host.nextStep(10, function () { host.writeAtomic(probe.missingSamePath, '{"summon":30,"epoch":"m1"}') })
    } else if (s === 10) {
      if (!host.ready("confirm create missingSamePath", true, 50)) return
      probe.clearEvents()
      confirmMissing.request(22)
      confirmMissing.request(23)
      host.nextStep(11, null)
    } else if (s === 11) {
      if (!host.ready("confirm created path 22->23", probe.hasId(23) && !confirmMissing.busy, 150)) return
      var ev11 = probe.lastEvent()
      host.check("queued read on previously missing path after file creation resolves ok and clears busy",
                 probe.eventIds() + "|" + ev11.kind + "|" + ev11.text + "|" + ev11.busy + "|" + confirmMissing.busy,
                 '23|ok|{"summon":30,"epoch":"m1"}|false|false')
      probe.clearEvents()
      confirmEmpty.request(40)
      confirmEmpty.path = ""
      confirmEmpty.request(41)
      host.nextStep(12, null)
    } else if (s === 12) {
      if (!host.ready("confirm empty path drain 40->41", probe.hasId(41) && !confirmEmpty.busy, 150)) return
      var ev12 = probe.lastEvent()
      host.check("emptying path before queued drain emits err cleanly and clears busy",
                 probe.eventIds() + "|" + ev12.kind + "|" + ev12.text + "|" + ev12.busy + "|" + confirmEmpty.busy,
                 "41|err||false|false")
      probe.destroyEvents = 0
      destroyLoader.active = true
      host.nextStep(13, null)
    } else if (s === 13) {
      if (!host.ready("confirm destroy loader", !!destroyLoader.item, 50)) return
      destroyLoader.item.request(50)
      destroyLoader.item.request(51)
      destroyLoader.active = false
      host.nextStep(14, null)
    } else if (s === 14) {
      if (!host.ready("confirm destroy settle", true, 200)) return
      host.check("destroying SummonConfirm with pending queued read emits no late finished",
                 probe.destroyEvents, 0)
      host.finish()
    }
  }
}
