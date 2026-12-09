"""Relay X11 to an isolated Xvfb started with -ac so the proxy needs no cookie."""

import queue
import select
import socket
import socketserver
import threading
from contextlib import contextmanager


X11_TCP_BASE_PORT = 6000
PROXY_CHUNK_BYTES = 65536


@contextmanager
def x11_proxy(upstream_display):
    # Sample input: ":99" (local Unix socket) or "127.0.0.1:1.0" (TCP).
    host, number = upstream_display.split(":")
    number = int(number.split(".")[0])
    accepted = queue.Queue()

    class Relay(socketserver.BaseRequestHandler):
        def handle(self):
            with socket.socket(socket.AF_INET if host else socket.AF_UNIX) as upstream:
                address = (host, X11_TCP_BASE_PORT + number) if host else f"/tmp/.X11-unix/X{number}"
                try:
                    upstream.connect(address)
                except OSError as error:
                    raise ConnectionError(
                        f"X11 proxy {self.server.display} could not connect to upstream "
                        f"DISPLAY {upstream_display}: {error}"
                    ) from error
                client = self.request
                accepted.put(client)
                peers = {client: upstream, upstream: client}
                try:
                    while True:
                        ready, _, _ = select.select(peers, [], [])
                        for source in ready:
                            data = source.recv(PROXY_CHUNK_BYTES)
                            if not data:
                                return
                            peers[source].sendall(data)
                except OSError:
                    return

    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Relay) as server:
        server.daemon_threads = True
        server.display = f"127.0.0.1:{server.server_address[1] - X11_TCP_BASE_PORT}"
        server.accepted = accepted
        thread = threading.Thread(target=server.serve_forever, args=(0.05,))
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()
