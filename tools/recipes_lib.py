"""CraftingData parsing shared by the crafting tests: recipe name -> network id."""
from bedrock_client import read_uvarint


def read_svarint(d, p):
    v, p = read_uvarint(d, p)
    return (v >> 1) ^ -(v & 1), p

def read_string(d, p):
    n, p = read_uvarint(d, p)
    return d[p:p + n].decode(errors="replace"), p + n

def skip_ingredient(d, p):
    """RecipeIngredient of CraftingData (protocol 2225)."""
    valid, p = read_uvarint(d, p)
    if not valid:
        _, p = read_svarint(d, p)  # aux 0x7fff
        _, p = read_svarint(d, p)  # count
        return p
    kind, p = read_string(d, p)
    if kind == "name":
        _, p = read_string(d, p); _, p = read_svarint(d, p)
    elif kind == "item_tag":
        _, p = read_string(d, p); _, p = read_svarint(d, p)
    elif kind == "molang":
        _, p = read_string(d, p); p += 2
    else:
        raise ValueError("unknown descriptor " + kind)
    _, p = read_svarint(d, p)  # count
    return p

def skip_output(d, p):
    iid, p = read_svarint(d, p)
    if iid == 0:
        return p
    p += 2
    _, p = read_uvarint(d, p)
    _, p = read_svarint(d, p)
    n, p = read_uvarint(d, p)
    return p + n

def skip_tail(d, p, shaped):
    p += 16
    _, p = read_string(d, p)
    _, p = read_svarint(d, p)
    if shaped:
        p += 1
    if d[p]:
        p += 1
        _, p = read_svarint(d, p)
        has = d[p]; p += 1
        if has:
            n, p = read_uvarint(d, p)
            for _ in range(n):
                p = skip_ingredient(d, p)
    else:
        p += 1
    return read_svarint(d, p)

def recipe_ids(c):
    """recipe name -> network id, from the CraftingData packet."""
    data = [d for pid, d in c.received if pid == 0x34]
    if not data:
        return {}
    d, p, out = data[-1], 0, {}
    for shaped in (True, False):
        n, p = read_uvarint(d, p)
        for _ in range(n):
            name, p = read_string(d, p)
            if shaped:
                _, p = read_svarint(d, p); _, p = read_svarint(d, p)
            k, p = read_uvarint(d, p)
            for _ in range(k):
                p = skip_ingredient(d, p)
            k, p = read_uvarint(d, p)
            for _ in range(k):
                p = skip_output(d, p)
            net, p = skip_tail(d, p, shaped)
            out[name] = net
    n, p = read_uvarint(d, p)  # multi recipes: UUID and network id
    for _ in range(n):
        u = d[p:p + 8][::-1] + d[p + 8:p + 16][::-1]
        p += 16
        net, p = read_uvarint(d, p)
        h = u.hex()
        out["multi:" + "-".join([h[:8], h[8:12], h[12:16], h[16:20], h[20:]])] = net
    for _ in range(3):  # user data, chemistry x2
        n, p = read_uvarint(d, p)
        if n:
            raise ValueError("unexpected recipes in an empty bucket")
    for transform in (True, False):  # smithing transform and trim
        n, p = read_uvarint(d, p)
        for _ in range(n):
            name, p = read_string(d, p)
            for _ in range(3):  # template, base, addition
                p = skip_ingredient(d, p)
            if transform:
                p = skip_output(d, p)
            _, p = read_string(d, p)  # block
            net, p = read_svarint(d, p)
            out[name] = net
    n, p = read_uvarint(d, p)  # potion mixes
    for _ in range(n * 6):
        _, p = read_svarint(d, p)
    n, p = read_uvarint(d, p)  # container mixes
    for _ in range(n * 3):
        _, p = read_svarint(d, p)
    n, p = read_uvarint(d, p)  # material reducer
    p += 1  # clean recipes
    if p != len(d):
        raise ValueError(f"CraftingData has {len(d) - p} bytes left over")
    return out
