"""A bot that downloads the resource packs of the server, shared by the pack and mod tests."""
import struct
from bedrock_client import Client, uvarint, read_uvarint, string


def read_string(d, p):
    n, p = read_uvarint(d, p)
    return d[p:p + n], p + n


class PackClient(Client):
    """Downloads every pack instead of saying it has them all."""
    def __init__(self, name):
        super().__init__(name)
        self.offered = []      # (uuid, version, size, must_accept)
        self.info = {}         # uuid -> (chunk count, size, sha256)
        self.data = {}         # uuid -> {index: bytes}
        self.stack = None
        self.chunk_offsets_ok = True

    def _handle(self, pid, d):
        if pid == 0x06:
            self.received.append((pid, d))
            must = d[0] == 1
            p = 4 + 16
            _, p = read_string(d, p)          # world template version
            n, p = read_uvarint(d, p)
            for _ in range(n):
                p += 16                        # uuid bytes
                version, p = read_string(d, p)
                size = struct.unpack_from("<Q", d, p)[0]; p += 8
                for _ in range(3):
                    _, p = read_string(d, p)   # key, sub pack, content id
                content_id = d[p - 36:p].decode()
                p += 3
                _, p = read_string(d, p)       # cdn url
                self.offered.append((content_id, version.decode(), size, must))
            if self.offered:
                ids = [f"{u}_{v}" for u, v, _, _ in self.offered]
                self.send(uvarint(0x08) + uvarint(1) + string("Downloading") + uvarint(len(ids)) + b"".join(string(i) for i in ids))
            else:
                self.send(uvarint(0x08) + uvarint(2) + string("DownloadingFinished"))
            return
        if pid == 0x52:
            uuid, p = read_string(d, 0)
            uuid = uuid.decode()
            chunk_size, count = struct.unpack_from("<II", d, p); p += 8
            size = struct.unpack_from("<Q", d, p)[0]; p += 8
            sha, p = read_string(d, p)
            self.info[uuid] = (count, size, sha, chunk_size)
            self.data[uuid] = {}
            self.send(uvarint(0x54) + string(uuid) + struct.pack("<I", 0))
            return
        if pid == 0x53:
            uuid, p = read_string(d, 0)
            uuid = uuid.decode()
            index = struct.unpack_from("<I", d, p)[0]; p += 4
            offset = struct.unpack_from("<Q", d, p)[0]; p += 8
            chunk, p = read_string(d, p)
            count, _, _, chunk_size = self.info[uuid]
            self.chunk_offsets_ok &= offset == index * chunk_size
            self.data[uuid][index] = chunk
            if index + 1 < count:
                self.send(uvarint(0x54) + string(uuid) + struct.pack("<I", index + 1))
            elif all(len(self.data[u]) == self.info[u][0] for u in self.info):
                self.send(uvarint(0x08) + uvarint(2) + string("DownloadingFinished"))  # have all packs now
            return
        if pid == 0x07:
            p = 1
            n, p = read_uvarint(d, p)
            self.stack = []
            for _ in range(n):
                u, p = read_string(d, p)
                v, p = read_string(d, p)
                _, p = read_string(d, p)
                self.stack.append((u.decode(), v.decode()))
        super()._handle(pid, d)
