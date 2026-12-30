#!/usr/bin/env python3
"""Writes the weights of ArtCNN C4F16 as crates/rosier-media/src/artcnn.rs reads them.

    scripts/artcnn-weights.py ArtCNN_C4F16.onnx crates/rosier-media/assets/artcnn-c4f16.bin

The model is ONNX/ArtCNN_C4F16.onnx of https://github.com/Artoriuz/ArtCNN (MIT)
at commit 30f83c014603e5a9b9f630ca17529d24c873418c. The output has, for each of the seven convolutions in turn,
the kernels ([out][in][row][column]) and then the biases, as 32-bit floats,
lowest byte first. Needs nothing but Python.
"""

import hashlib
import struct
import sys

SHA256 = "7a6436299b8c757dbb7084ac39a25c310db1941133e73d1ee3e74c8b3bddc1ca"
SHAPES = [(16, 1), *[(16, 16)] * 5, (4, 16)]


def fields(data):
    """The fields of a protobuf message, as (number, value)."""
    at = 0

    def varint():
        nonlocal at
        value = shift = 0
        while True:
            byte = data[at]
            at += 1
            value |= (byte & 127) << shift
            shift += 7
            if byte < 128:
                return value

    while at < len(data):
        key = varint()
        kind = key & 7
        if kind == 0:
            value = varint()
        elif kind == 2:
            size = varint()
            value = data[at : at + size]
            at += size
        elif kind == 5:
            value = data[at : at + 4]
            at += 4
        elif kind == 1:
            value = data[at : at + 8]
            at += 8
        else:
            sys.exit(f"field of kind {kind}")
        yield key >> 3, value


def tensor(data):
    dims, name, raw = [], "", b""
    for number, value in fields(data):
        if number == 1:
            dims += [value] if isinstance(value, int) else list(value)
        elif number == 8:
            name = value.decode()
        elif number == 9:
            raw = value
    return name, dims, raw


def main():
    data = open(sys.argv[1], "rb").read()
    if hashlib.sha256(data).hexdigest() != SHA256:
        sys.exit("not the model this was written for")
    graph = next(v for n, v in fields(data) if n == 7)
    tensors = {name: (dims, raw) for name, dims, raw in (tensor(v) for n, v in fields(graph) if n == 5)}
    convs = []
    for number, value in fields(graph):
        if number == 1:
            node = list(fields(value))
            kind = next(v.decode() for n, v in node if n == 4)
            print(kind, [v.decode() for n, v in node if n == 1], "->", [v.decode() for n, v in node if n == 2])
            if kind == "Conv":
                convs.append([v.decode() for n, v in node if n == 1][1:])
    out = b""
    for (cout, cin), (kernel, bias) in zip(SHAPES, convs, strict=True):
        dims, raw = tensors[kernel]
        assert dims == [cout, cin, 3, 3] and len(raw) == cout * cin * 9 * 4, (kernel, dims)
        assert len(tensors[bias][1]) == cout * 4, bias
        out += raw + tensors[bias][1]
    assert len(out) == struct.calcsize("f") * 12_340
    open(sys.argv[2], "wb").write(out)


main()
