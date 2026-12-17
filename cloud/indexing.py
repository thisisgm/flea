"""Battery-aware, bounded background metadata walks."""

import sqlite3
import time

from transfers import Transfer


def index(command, stores):
    # The timer also checks AC power. Fail closed if connectivity is unknown.
    if command(["nmcli", "-t", "-f", "CONNECTIVITY", "general"]) != "full":
        return
    devices = command(
        ["nmcli", "-g", "GENERAL.STATE,GENERAL.METERED", "device", "show"]
    )
    meters = []
    for section in devices.split("\n\n"):
        fields = section.splitlines()
        if fields and fields[0].startswith("100 "):
            if len(fields) != 2:
                return
            meters.append(fields[1])
    if not meters or not all(x.lower().startswith("no") for x in meters):
        return
    for drive in stores().values():
        if not drive.mounted():
            continue
        try:
            drive.scan("")
            for _ in range(12):
                directory = drive.pending()
                if directory is None:
                    break
                time.sleep(1)
                try:
                    drive.scan(directory)
                except (OSError, ValueError):
                    # An inaccessible child must not starve other accounts.
                    break
            budget = 128 << 20
            for row in drive.stale_pins():
                if row["size"] > budget:
                    break
                Transfer(drive, row["path"], "Pin").perform()
                budget -= row["size"]
        except (OSError, ValueError, sqlite3.Error):
            continue
