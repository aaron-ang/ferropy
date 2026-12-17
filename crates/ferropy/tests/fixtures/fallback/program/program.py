import collections, decimal, hashlib, json, sqlite3, ssl, sys
from helper import double

def untyped(x):
    return x * 2

counts = collections.Counter("abracadabra")
print(json.dumps({"a": [1, 2]}), untyped(21), double(4))
print(counts.most_common(2), decimal.Decimal("1.1") * 3)
print(hashlib.sha256(b"x").hexdigest()[:12])
print(sqlite3.connect(":memory:").execute("select 1 + 1").fetchone())
print(ssl.PROTOCOL_TLS_CLIENT.name)
print(__name__)
print(json.dumps(sys.argv))
