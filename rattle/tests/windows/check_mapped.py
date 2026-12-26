#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""check_mapped.py --size SECTION EXE prints the size in the file of that section, which build.sh uses to find a program whose section
fills its pages exactly.
check_mapped.py EXE [--imports DLL!NAME,...] [--entry HEX]: reads a PE written by the linker for Windows (`pe::mapped`), with
`struct` only, and checks what Windows needs of it: the headers, the sections (page aligned, one after the other, not both writable
and executable, entry in the code), the import directory (names in the lookup table, an address table that starts as its copy, and
the address table first in the last section, where the runtime looks for it) and the relocation directory. With `--imports`, the
imports are exactly that list, in that order (the runtime calls them by number). With `--uses`, the imports are the runtime's 13
and exactly the functions of that list, once each, in the order of the closed list (see below). With `--entry`, the code at
the entry point starts with those bytes.

The table is the runtime's 13 functions first (the three of `api-ms-win-core-synch-l1-2-0.dll`, then ten of `kernel32.dll`), and then the program's, each DLL once, in the order of
the closed list (`compiler/backend/abi/ffi/foreign/src/windows/known_imports.rt`): its DLLs in the order of their first function there, and
the functions of a DLL in the order there. A call of an import is `lea rax, [rip + table]; mov rax, [rax + 8 * number]`
and then `call rax` (the runtime) or `jmp rax` (the routine that the link adds for each function of the program, which an
adapter calls). Every such site has to point at the address table and at the slot of a function (not at a zero that ends
a DLL's list, not beyond the table). The runtime's sites use only its 13 slots, and the routines use each slot after
those 13, and no other except those 13, once. Exits 1 on the first rule that fails."""
import os, re, struct, sys

PAGE = 4096
if sys.argv[1] == '--size':
    exe, wanted = sys.argv[3], sys.argv[2].encode()
    data = open(exe, 'rb').read()
    p = struct.unpack_from('<I', data, 0x3c)[0]
    for i in range(struct.unpack_from('<H', data, p + 6)[0]):
        name, _, _, raw, _ = struct.unpack_from('<8sIIII', data, p + 24 + 240 + 40 * i)
        if name.rstrip(b'\0') == wanted:
            print(raw); sys.exit(0)
    sys.exit(1)

def fail(why):
    print(f"FAIL {sys.argv[1]}: {why}"); sys.exit(1)
def need(ok, why):
    if not ok: fail(why)

d = open(sys.argv[1], 'rb').read()
need(d[:2] == b'MZ', 'no MZ')
pe = struct.unpack_from('<I', d, 0x3c)[0]
need(d[pe:pe + 4] == b'PE\0\0', 'no PE signature')
machine, count, _, _, _, osize, chars = struct.unpack_from('<HHIIIHH', d, pe + 4)
need(machine == 0x8664 and osize == 240 and chars & 2, 'not an x64 executable image')
o = pe + 24
(magic,) = struct.unpack_from('<H', d, o); need(magic == 0x20b, 'not PE32+')
entry, = struct.unpack_from('<I', d, o + 16)
base, salign, falign = struct.unpack_from('<QII', d, o + 24)
need(salign == PAGE and falign == PAGE, 'alignments are not equal to a page')
image, headers = struct.unpack_from('<II', d, o + 56)
need(headers == PAGE, 'headers are not one page')
dll = struct.unpack_from('<H', d, o + 70)[0]
need(dll & 0x100, 'NX_COMPAT is missing')
reserve, commit = struct.unpack_from('<QQ', d, o + 72)
need(commit < reserve, 'stack commit is not below the reserve (Windows would round the reserve up)')
dirs = [struct.unpack_from('<II', d, o + 112 + 8 * i) for i in range(16)]
secs = []
for i in range(count):
    n, vs, rva, raw, off = struct.unpack_from('<8sIIII', d, o + 240 + 40 * i)
    fl = struct.unpack_from('<I', d, o + 240 + 40 * i + 36)[0]
    secs.append((n.rstrip(b'\0').decode(), vs, rva, raw, off, fl))
end = PAGE
for n, vs, rva, raw, off, fl in secs:
    need(rva % PAGE == 0 and off % PAGE == 0 and raw % PAGE == 0, f'{n} is not on pages')
    need(rva == end, f'{n} does not start where the one before it ends')
    need(off + raw <= len(d), f'{n} is not all in the file')
    need(not (fl & 0x20000000 and fl & 0x80000000), f'{n} is writable and executable')
    # The loader takes a section to end at its virtual size rounded up to a page (the file's size only if that is 0).
    end = rva + ((vs or raw) + PAGE - 1) // PAGE * PAGE
need(image == end, f'SizeOfImage {image:#x} is not the end of the last section {end:#x}')

def section_of(rva):
    for s in secs:
        if s[2] <= rva < s[2] + (s[1] or s[3]): return s
    fail(f'RVA {rva:#x} is in no section')
def at(rva, size=0):
    n, vs, r, raw, off, fl = section_of(rva)
    need(rva - r + size <= raw, f'{n}: {rva:#x} is not in the file part')
    return off + rva - r
code = section_of(entry)
need(code[5] & 0x20000000, 'the entry point is not in code')
if '--entry' in sys.argv:
    want = bytes.fromhex(sys.argv[sys.argv.index('--entry') + 1])
    need(d[at(entry, len(want)):][:len(want)] == want, 'the entry point is not the first instruction of the runtime')

imp, impsize = dirs[1]; iat, iatsize = dirs[12]
need(imp and iat, 'no import or IAT directory')
need(iat == secs[-1][2], 'the address table is not the start of the last section')
p = at(imp, impsize)
names = []
slots = []  # for each slot of the address table: DLL!NAME, or None at the zero that ends a DLL's list
dlls = []
while True:
    lookup, _, _, name, first = struct.unpack_from('<IIIII', d, p)
    if not (lookup or name or first): break
    dllname = d[at(name):].split(b'\0')[0].decode()
    need(dllname not in dlls, f'{dllname} has two lists')
    dlls.append(dllname)
    need(first == iat + 8 * len(slots), f'the address table of {dllname} is not where the one before it ends')
    q, a = at(lookup), at(first, 8)
    while True:
        (entry_l,) = struct.unpack_from('<Q', d, q); (entry_a,) = struct.unpack_from('<Q', d, a)
        need(entry_l == entry_a, 'the address table does not start as a copy of the lookup table')
        if entry_l == 0:
            slots.append(None); break
        need(not entry_l >> 63, 'import by ordinal')
        names.append(dllname + '!' + d[at(entry_l) + 2:].split(b'\0')[0].decode())
        slots.append(names[-1])
        q += 8; a += 8
    p += 20
need(names, 'imports nothing')
need(len(set(names)) == len(names), 'a function is imported twice')
SYNCH = 'api-ms-win-core-synch-l1-2-0.dll'
RUNTIME = [SYNCH + '!' + n for n in ('WaitOnAddress', 'WakeByAddressSingle', 'WakeByAddressAll')] + ['kernel32.dll!' + n for n in (
    'TerminateProcess', 'GetStdHandle', 'WriteFile', 'VirtualAlloc', 'VirtualFree', 'SetErrorMode', 'CreateThread', 'CloseHandle', 'SwitchToThread', 'GetLastError')]
need(names[:len(RUNTIME)] == RUNTIME and dlls[:2] == [SYNCH, 'kernel32.dll'], "the table does not start with the runtime's 13 functions")
# The rest follows the closed list: the order of its DLLs and of its functions.
known = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'compiler', 'backend', 'abi', 'ffi', 'foreign', 'src', 'windows', 'known_imports.rt')
if os.path.exists(known):
    listed = [dll + '!' + fn for dll, fn in re.findall(r'\("([^"]+)", "([^"]+)"\)', open(known, encoding='utf-8').read())]
    for n in names[len(RUNTIME):]:
        need(n in listed, f'{n} is not in the closed list')
    rest = names[len(RUNTIME):]
    order = lambda dll: min(listed.index(n) for n in listed if n.startswith(dll + '!'))
    need(rest == sorted(rest, key=lambda n: (n.split('!')[0] != 'kernel32.dll', order(n.split('!')[0]), listed.index(n))),
         'the functions of the program are not in the order of the closed list, by DLL')
if '--imports' in sys.argv:
    want = sys.argv[sys.argv.index('--imports') + 1].split(',')
    need(names == want, f'imports {names}, wanted {want}')
if '--uses' in sys.argv:
    # The functions that the program's code reaches (the runtime's 13 are there anyway): the table is those, once, in
    # the closed list's order.
    need(os.path.exists(known), 'the closed list is not there')
    used = {u for u in sys.argv[sys.argv.index('--uses') + 1].split(',') if u and u not in RUNTIME}
    for u in used:
        need(u in listed, f'--uses names {u}, which is not in the closed list')
    first = lambda dll: min(listed.index(m) for m in listed if m.startswith(dll + '!'))
    want = RUNTIME + sorted(used, key=lambda n: (n.split('!')[0] != 'kernel32.dll', first(n.split('!')[0]), listed.index(n)))
    need(names == want, f'imports {names}, wanted {want}')
# The code finds the address table by a place that the linker names, so the table has to be there: every site of that
# form in the code points at it and at a function's slot.
text = [s for s in secs if s[5] & 0x20000000][0]
code_bytes = d[text[4]:text[4] + text[3]]
sites = {'call': [], 'jmp': []}
pattern = rb'\x48\x8d\x05(....)(?:\x48\x8b\x00|\x48\x8b\x40(.)|\x48\x8b\x80(....))(?:(\xff\xd0)|\xff\xe0)'
for m in re.finditer(pattern, code_bytes, re.S):
    where = text[2] + m.start()
    target = where + 7 + struct.unpack('<i', m.group(1))[0]
    need(target == iat, f'a call through the import table at {where:#x} looks at {target:#x}, not at the table {iat:#x}')
    offset = 0 if m.group(2) is None and m.group(3) is None else struct.unpack('<b', m.group(2))[0] if m.group(2) is not None else struct.unpack('<i', m.group(3))[0]
    need(offset >= 0 and offset % 8 == 0 and offset // 8 < len(slots), f'a call through the import table at {where:#x} uses offset {offset}, beyond the table')
    need(slots[offset // 8] is not None, f'a call through the import table at {where:#x} uses the zero that ends a DLL list (slot {offset // 8})')
    sites['call' if m.group(4) else 'jmp'].append(offset // 8)
need(sites['call'] or sites['jmp'], 'no call goes through the import table')
# The runtime calls its 13 by number, and the link adds one routine for each other function, which jumps through its
# slot. A program that gives Windows a function of its own to call (`_enter`) has the runtime call three more by number, the
# slots of a thread (`TlsAlloc`, `TlsGetValue` and `TlsSetValue`): all three, or none.
THREAD_SLOTS = ['kernel32.dll!' + n for n in ('TlsAlloc', 'TlsGetValue', 'TlsSetValue')]
needs_enter = [n for n in THREAD_SLOTS if n in slots]
need(not needs_enter or len(needs_enter) == 3, f'only some of the thread slot functions are imported: {needs_enter}')
own = [i for i, n in enumerate(slots) if n in RUNTIME]
thread_slots = [i for i, n in enumerate(slots) if n in needs_enter]
need(set(sites['call']) <= set(own + thread_slots), f"the runtime's calls use the slots {sorted(set(sites['call']))}, which are not all its 13, {own}, and the thread slots {thread_slots}")
need(set(thread_slots) <= set(sites['call']), f'the thread slot functions at {thread_slots} are imported, and the runtime calls none of them')
others = [i for i, n in enumerate(slots) if n is not None and n not in RUNTIME and n not in needs_enter]
jumps = sorted(sites['jmp'])
need(len(set(jumps)) == len(jumps), f'two routines jump through one slot: {jumps}')
need(set(others) <= set(jumps) and set(jumps) - set(others) <= set(own),
     f'the routines for the imports jump through the slots {jumps}, and the table has {others} besides the runtime\'s {own}')
rel, relsize = dirs[5]
if rel:
    r = at(rel, relsize)
    done = 0
    while done < relsize:
        page, size = struct.unpack_from('<II', d, r + done)
        need(size >= 8 and size % 4 == 0, 'bad relocation block')
        done += size
    need(done == relsize, 'relocation blocks do not fill the directory')
# The debug directory (`check_image.py` judges images of `pe::write`, which have another layout, and cannot read this one; the
# build id is read the same way as there). One entry of type 16 (REPRO) in a section, whose data is a length and a hash of the whole file
# with the hash's own bytes zero, and that the writer filled in last.
M64 = (1 << 64) - 1
def folded(a, b):
    product = (a & M64) * (b & M64)
    return (product & M64) ^ (product >> 64)
def fold_hash(word, data):
    """`FoldHasher` of library/core/src/hash/fold.rt over `write_u64(word)` and `write(data)`, as in check_image.py."""
    def read(end, n): return int.from_bytes(data[end - n:end], 'little')
    state = folded(0x243F6A8885A308D3 ^ word, 0x9E3779B97F4A7C15 ^ (8 << 1))
    n = len(data)
    state = (state + n) & M64
    at_ = 0
    while n - at_ > 16:
        at_ += 16
        state = folded(read(at_ - 8, 8) ^ state, read(at_, 8) ^ 0x9E3779B97F4A7C15)
    first = 8 if n < 16 else n - 8
    return folded(read(first, 8) ^ state, read(n, 8) ^ 0x9E3779B97F4A7C15)
dbg, dbgsize = dirs[6]
need(dbgsize == 28, 'the debug directory is not one entry of 28 bytes')
e = at(dbg, 28)
chars_, stamp_d, major, minor, dtype, dsize, daddr, dptr = struct.unpack_from('<IIHHIIII', d, e)
need(dtype == 16 and dsize == 36, 'the debug entry is not a REPRO entry of 36 bytes')
need(dptr == at(daddr, 36), 'the debug entry\'s pointer is not where its address is in the file')
need(struct.unpack_from('<I', d, dptr)[0] == 32, 'the build id length word is not 32')
sealed = d[dptr + 4:dptr + 36]
need(any(sealed), 'the build id is not filled in (all zero)')
zeroed = d[:dptr + 4] + bytes(32) + d[dptr + 36:]
need(sealed == b''.join(struct.pack('<Q', fold_hash(w, zeroed)) for w in range(4)), 'the build id is not the hash of the file')
print(f"OK   {sys.argv[1]}: {len(secs)} sections, entry {entry:#x}, imports {', '.join(names)}")
