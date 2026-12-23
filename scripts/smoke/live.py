"""The smoke test's live server: a WebSocket echo at /, server-sent events at
/events, and a POST answered in pieces at /stream. Run with a port number."""
import base64, hashlib, socket, struct, sys, threading, time

HEAD = "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nTransfer-Encoding: chunked\r\nContent-Type: %s\r\n\r\n"


def exactly(c, n):
    out = b""
    while len(out) < n:
        more = c.recv(n - len(out))
        if not more:
            raise EOFError
        out += more
    return out


def echo(c):
    while True:
        a, b = exactly(c, 2)
        n = b & 127
        if n == 126:
            n = struct.unpack(">H", exactly(c, 2))[0]
        elif n == 127:
            n = struct.unpack(">Q", exactly(c, 8))[0]
        mask = exactly(c, 4)
        d = bytes(x ^ mask[i & 3] for i, x in enumerate(exactly(c, n)))
        size = bytes([n]) if n < 126 else b"\x7e" + struct.pack(">H", n) if n < 65536 else b"\x7f" + struct.pack(">Q", n)
        c.sendall(bytes([a]) + size + d)
        if a & 15 == 8:
            return


def serve(c):
    try:
        req = b""
        while b"\r\n\r\n" not in req:
            req += c.recv(4096)
        head = req.decode("latin1")
        path = head.split(" ")[1]
        lines = {k.lower(): v.strip() for k, _, v in (l.partition(":") for l in head.split("\r\n")[1:])}
        if "sec-websocket-key" in lines:
            ok = base64.b64encode(hashlib.sha1((lines["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            c.sendall(f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {ok}\r\n\r\n".encode())
            echo(c)
        else:
            events = path == "/events"
            c.sendall((HEAD % ("text/event-stream" if events else "text/plain")).encode())
            for n in range(3):
                part = f"data: {n}\n\n" if events else f"{n}."
                c.sendall(f"{len(part):x}\r\n{part}\r\n".encode())
                time.sleep(0.2)
            c.sendall(b"0\r\n\r\n")
    except (EOFError, OSError):
        pass
    finally:
        c.close()


s = socket.create_server(("127.0.0.1", int(sys.argv[1])))
while True:
    threading.Thread(target=serve, args=(s.accept()[0],), daemon=True).start()
