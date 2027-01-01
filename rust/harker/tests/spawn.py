import bisect, os, struct, subprocess, sys
d = open(sys.argv[1], 'rb').read()
way = struct.unpack('<64Q', d[:512]); maps = []
for l in d[512:].decode(errors='replace').splitlines():
    f = l.split(None, 5)
    if len(f) == 6: a, b = (int(x, 16) for x in f[0].split('-')); maps.append((a, b, int(f[2], 16), f[5]))
seen = {}
def name(path, off):
    if path not in seen:
        t = subprocess.run(['nm', '-DC', '--defined-only', path], capture_output=True, text=True).stdout.splitlines()
        seen[path] = sorted((int(x.split()[0], 16), x.split(None, 2)[2][:150]) for x in t if x[:1] in '0123456789abcdef' and len(x.split(None, 2)) == 3)
    # the address in the file is not the one in memory: the segment's own difference
    for l in subprocess.run(['readelf', '-lW', path], capture_output=True, text=True).stdout.splitlines():
        f = l.split()
        if f[:1] == ['LOAD'] and int(f[1], 16) <= off < int(f[1], 16) + int(f[4], 16): off += int(f[2], 16) - int(f[1], 16); break
    i = bisect.bisect(seen[path], (off, chr(0x10ffff))) - 1
    return f'{seen[path][i][1]}+{off - seen[path][i][0]:#x}' if i >= 0 else hex(off)
for w in way:
    w &= (1 << 48) - 1 # return addresses are signed
    m = next((m for m in maps if m[0] <= w < m[1]), None)
    if w: print(hex(w - m[0] + m[2]) if m else '', hex(w), m and os.path.basename(m[3]), m and os.path.exists(m[3]) and name(m[3], w - m[0] + m[2]))
