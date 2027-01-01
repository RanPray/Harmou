# For gdb, attached to a program in Harker: waits for its fault and tells where each frame is, by file and nearest name.
import gdb, re, subprocess, bisect
for s in ('SIGSYS', 'SIGPIPE', 'SIGCHLD', 'SIG34', 'SIG35', 'SIG36', 'SIG37', 'SIG38', 'SIG39', 'SIG40', 'SIG41', 'SIG42'):
    gdb.execute('handle %s nostop noprint pass' % s, to_string=True)
gdb.execute('set pagination off')
print(gdb.execute('continue', to_string=True)[-600:])
names = {}
def near(file, at):
    if file not in names:
        out = subprocess.run(['nm', '-DC', '--defined-only', file], capture_output=True, text=True).stdout
        names[file] = sorted((int(l.split()[0], 16), l.split(None, 2)[2]) for l in out.splitlines() if len(l.split(None, 2)) == 3)
    i = bisect.bisect(names[file], (at, '~')) - 1
    return '%s+%#x' % (names[file][i][1][:110], at - names[file][i][0]) if i >= 0 else ''
maps = []
for l in open('/proc/%d/maps' % gdb.selected_inferior().pid):
    w = l.split(None, 5); a, b = (int(x, 16) for x in w[0].split('-')); maps.append((a, b, int(w[2], 16), w[5].strip() if len(w) > 5 else ''))
def segments(file):
    out = subprocess.run(['readelf', '-lW', file], capture_output=True, text=True).stdout
    return [[int(x, 16) for x in l.split()[1:5]] for l in out.splitlines() if l.strip().startswith('LOAD')]
def where(pc):
    for a, b, off, f in maps:
        if a <= pc < b:
            at = pc - a + off
            for o, v, _, n in (segments(f) if f.startswith('/') else []):
                if o <= at < o + n: at = at - o + v; break
            return '%s %#x %s' % (f.split('/root/')[-1] or 'no file', at, near(f, at) if f.startswith('/') else '')
    return '?'
reg = lambda n: int(gdb.parse_and_eval('$' + n)) & 0xffffffffffffffff
print('thread', gdb.selected_thread().name, 'registers', ' '.join('x%d=%x' % (i, reg('x%d' % i)) for i in range(29)))
print('pc', hex(reg('pc')), where(reg('pc'))); print('lr', where(reg('x30')))
print(gdb.execute('x/6i $pc-16', to_string=True))
fp = reg('x29')
for _ in range(28):
    try: fp, lr = (int.from_bytes(gdb.selected_inferior().read_memory(fp + k, 8).tobytes(), 'little') for k in (0, 8))
    except gdb.MemoryError: break
    print('  ', where(lr & (1 << 48) - 1))
    if not fp: break
gdb.execute('kill')
