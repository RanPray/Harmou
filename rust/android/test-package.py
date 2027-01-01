"""Makes a small package of the same form as HUAWEI's out of made-up files, for the test in an emulator: test-package.py OUT.zip"""
import hashlib, os, struct, subprocess, sys, tempfile, zlib
with tempfile.TemporaryDirectory() as t:
    images = []
    for name, folder in [("system", "system/etc"), ("vendor", "etc"), ("sys_prod", "etc"), ("chip_prod", "etc"), ("cust", "etc")]:
        d = f"{t}/{name}/{folder}"
        os.makedirs(d)
        open(f"{d}/file", "w").write(name * 200_000)
        open(f"{d}/noise", "wb").write(os.urandom(6_000_000))
        subprocess.run(["mkfs.erofs", "-zlz4", f"{t}/{name}.img", f"{t}/{name}"], check=True, stdout=subprocess.DEVNULL)
        images.append((name, open(f"{t}/{name}.img", "rb").read()))
entries = b"".join(("/" + n).encode().ljust(47, b"\0") + struct.pack("<Q", len(b)) + hashlib.sha256(b).digest() for n, b in images)
update = struct.pack("<HH", 1, 8) + bytes(8) + struct.pack("<HH", 5, len(entries)) + entries + b"".join(b for _, b in images)
out, table = b"", b""
for name, data in [(b"package_info", b"deviceModel=HBN-AL00\nversionCode=20700130\n"), (b"update.bin", update)]:
    z = zlib.compressobj(1, zlib.DEFLATED, -15)
    packed = z.compress(data) + z.flush()
    head = struct.pack("<HHHHHIIIHH", 20, 0, 8, 0, 0x21, zlib.crc32(data), len(packed), len(data), len(name), 0)
    table += b"PK\1\2\x14\0" + head + bytes(10) + struct.pack("<I", len(out)) + name
    out += b"PK\3\4" + head + name + packed
open(sys.argv[1], "wb").write(out + table + b"PK\5\6" + struct.pack("<HHHHIIH", 0, 0, 2, 2, len(table), len(out), 0))
