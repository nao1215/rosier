#!/usr/bin/env python3
"""Checks two rules of v1 that oasdiff lets through.

A field that becomes required breaks a newer client reading an older server,
and an operation ID that moves to another path changes what a session allows.
Usage: api_compat.py BASE.json HEAD.json
"""
import json
import sys


def path_operations(item):
    for method in ("get", "put", "post", "delete", "options", "head", "patch", "trace"):
        if method in item:
            yield method, item[method]


def operations(doc):
    return {
        (method, path): op["operationId"]
        for path, item in doc["paths"].items()
        for method, op in path_operations(item)
    }


def problems(base, head):
    found = []
    for key, old in operations(base).items():
        new = operations(head).get(key)
        if new is not None and new != old:
            found.append(f"{key[0].upper()} {key[1]} changed its operationId from {old} to {new}")
    old_schemas = base["components"]["schemas"]
    for name, schema in head["components"]["schemas"].items():
        if name not in old_schemas:
            continue
        added = set(schema.get("required", [])) - set(old_schemas[name].get("required", []))
        for field in sorted(added):
            found.append(f"{name}.{field} became required; make it optional within v1")
    return found


def self_test():
    def doc(op, required):
        return {
            "paths": {"/items/{item_id}/stars": {"put": {"operationId": op}}},
            "components": {"schemas": {"Session": {"required": required}}},
        }

    base = doc("setStars", ["api_version"])
    assert problems(base, base) == []
    summarized = doc("setStars", ["api_version"])
    summarized["paths"]["/items/{item_id}/stars"]["summary"] = "Item rating"
    assert problems(base, summarized) == []
    assert len(problems(base, doc("setFavorite", ["api_version"]))) == 1
    assert len(problems(base, doc("setStars", ["api_version", "extra"]))) == 1
    assert problems(doc("setStars", ["api_version", "old"]), base) == []


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        return
    with open(sys.argv[1]) as f:
        base = json.load(f)
    with open(sys.argv[2]) as f:
        head = json.load(f)
    found = problems(base, head)
    for line in found:
        print(line, file=sys.stderr)
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
