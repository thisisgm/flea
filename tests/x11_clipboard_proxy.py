"""An isolated relay that lets the clipboard test drop one X11 connection."""

import queue
import select
import socket
import socketserver
import threading
from contextlib import contextmanager


@contextmanager
def x11_proxy(upstream_display):
    host, number = upstream_display.split(":")
    number = int(number.split(".")[0])
    accepted = queue.Queue()

    class Relay(socketserver.BaseRequestHandler):
        def handle(self):
            with socket.socket(socket.AF_INET if host else socket.AF_UNIX) as upstream:
                upstream.connect((host, 6000 + number) if host else f"/tmp/.X11-unix/X{number}")
                client = self.request
                accepted.put(client)
                peers = {client: upstream, upstream: client}
                try:
                    while True:
                        ready, _, _ = select.select(peers, [], [])
                        for source in ready:
                            data = source.recv(65536)
                            if not data:
                                return
                            peers[source].sendall(data)
                except OSError:
                    return

    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Relay) as server:
        server.daemon_threads = True
        server.display = f"127.0.0.1:{server.server_address[1] - 6000}"
        server.accepted = accepted
        thread = threading.Thread(target=server.serve_forever, args=(0.05,))
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()
