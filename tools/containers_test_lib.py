"""Helpers shared by the container tests: commands, item stack requests and chest windows."""
import struct
from bedrock_client import uvarint, svarint, read_uvarint, string


def command(c, line):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + b"\x00" + string(""))


def slot(container, s, stack_id=0):
    return bytes([container]) + b"\x00" + bytes([s]) + struct.pack("<i", stack_id)


def request(req_id, actions):
    body = svarint(req_id) + uvarint(len(actions))
    for ty, data in actions:
        body += uvarint(ty) + b"\x00" + data
    body += uvarint(0) + struct.pack("<i", 0)
    return uvarint(0x93) + uvarint(1) + body


def read_item(d, p):
    iid, count = struct.unpack("<hH", d[p:p + 4]); p += 4
    _, p = read_uvarint(d, p)
    if d[p]:
        p += 1; _, p = read_uvarint(d, p)
    else:
        p += 1
    _, p = read_uvarint(d, p)
    n, p = read_uvarint(d, p); p += n
    return (iid, count), p


def contents(c, window):
    """Items of the last InventoryContent for `window`."""
    for pid, d in reversed(c.received):
        if pid != 0x31:
            continue
        w, p = read_uvarint(d, 0)
        if w != window:
            continue
        n, p = read_uvarint(d, p)
        items = []
        for _ in range(n):
            it, p = read_item(d, p)
            items.append(it)
        return items
    return None


def open_chest(c, pos):
    """Click the container; returns its window id (or None)."""
    n = len(c.received)
    c.place_block(pos, 1, 0)
    c.pump(4.0, lambda: any(p == 0x2e for p, _ in c.received[n:]) and any(p == 0x31 for p, _ in c.received[n:]))
    opens = [d for p, d in c.received[n:] if p == 0x2e]
    return opens[-1][0] if opens else None


def close_chest(c, window):
    c.send(uvarint(0x2f) + bytes([window, 0]) + b"\x00")
    c.pump(1.0)
