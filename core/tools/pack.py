"""Encode a trusted runtime projection. This tool cannot approve a definition."""
import argparse
import json
import math
from pathlib import Path
import re
import struct
import zlib


def fields(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate field")
    if list(result) == ["$bytes"]:
        return bytes.fromhex(result["$bytes"])
    if any(not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_.-]*", key) for key in result):
        raise ValueError("invalid field name")
    return result


def block(data):
    return struct.pack("<I", len(data)) + data


def encode(v):
    if isinstance(v, bool):
        return b"\x02" if v else b"\x01"
    if isinstance(v, int):
        return b"\x03" + struct.pack("<q", v)
    if isinstance(v, float) and math.isfinite(v):
        return b"\x04" + struct.pack("<d", v or 0.0)
    if isinstance(v, str):
        return b"\x05" + block(v.encode())
    if isinstance(v, bytes):
        return b"\x06" + block(v)
    if isinstance(v, list):
        return b"\x07" + struct.pack("<I", len(v)) + b"".join(map(encode, v))
    if isinstance(v, dict):
        return b"\x08" + struct.pack("<I", len(v)) + b"".join(
            block(k.encode()) + encode(v[k]) for k in sorted(v)
        )
    raise ValueError("unsupported value")


def pack(source):
    definition = json.loads(source, object_pairs_hook=fields)
    for timer in definition["timers"].values():
        if timer["first"] is None:
            timer["first"] = (1 << 63) - 1
    payload = b"\x01\x00" + encode(definition)
    payload += struct.pack("<I", zlib.crc32(payload))
    return struct.pack("<4sBBQ", b"RYNT", 2, 1, len(payload)) + payload


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    data = pack(args.source.read_text(encoding="utf-8"))
    if args.check:
        if data != args.output.read_bytes():
            parser.error("packet does not match its source")
    else:
        if args.source.resolve() == args.output.resolve():
            parser.error("output would overwrite source")
        args.output.write_bytes(data)
    print(f"{args.output} ({len(data)} bytes)")
