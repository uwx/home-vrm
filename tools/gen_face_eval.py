#!/usr/bin/env python3
"""Generate crates/pshome-format/src/face_eval_data.rs from the debug executable.

Emits the two facial expression sets: the 16-byte descriptor table, the vector
counts, and the instruction words of the compiled evaluator functions plus the
shared helpers they call. The formulas are the game's own PowerPC code; the
Rust side interprets it (see face_eval.rs).

Run from the repo root:  python tools/gen_face_eval.py
Inputs:    I:/.tmp_research/PSHOME.elf
           I:/pshome-vrm/out/eval_tables_probe.txt  (IDA disassembly of the ctors)
Output:    crates/pshome-format/src/face_eval_data.rs
"""
import re
import struct

ELF = 'I:/.tmp_research/PSHOME.elf'
DISASM = 'I:/pshome-vrm/out/eval_tables_probe.txt'
OUT = 'I:/pshome-vrm/crates/pshome-format/src/face_eval_data.rs'

elf = open(ELF, 'rb').read()

# --- ELF section addressing -------------------------------------------------
so = struct.unpack_from('>Q', elf, 0x28)[0]
shentsize, shnum, shstrndx = struct.unpack_from('>HHH', elf, 0x3a)
strtab_off = struct.unpack_from('>Q', elf, so + shstrndx * shentsize + 0x18)[0]
secs = []
for i in range(shnum):
    e = so + i * shentsize
    nm, typ, flags, addr, off, size = struct.unpack_from('>IIQQQQ', elf, e)
    end = elf.index(b'\x00', strtab_off + nm)
    if size and typ != 8:
        secs.append((addr, off, size))


def v2o(va):
    for a, o, s in secs:
        if a <= va < a + s:
            return o + (va - a)
    return None


def word(va):
    o = v2o(va)
    if o is None:
        raise KeyError(hex(va))
    return struct.unpack_from('>I', elf, o)[0]


OPD_A, OPD_O = 0xc7d0b8, 0xc6d0b8


def opd_code(i):
    return struct.unpack_from('>I', elf, OPD_O + i * 8)[0]


def table_codes(off, n):
    return [opd_code((struct.unpack_from('>I', elf, off + 4 * i)[0] - OPD_A) // 8) for i in range(n)]


MALE_CODES = table_codes(0xef55a4, 46)
FEMALE_CODES = table_codes(0xef5480, 48)

# --- constructor emulation --------------------------------------------------
src = open(DISASM).read()
ins_txt = {int(a, 16): (op, args.split('#')[0].strip())
           for a, op, args in re.findall(r'^([0-9a-f]{8}) +(\S+) *(.*)$', src, re.M)}


def imm(s):
    s = s.strip()
    return int(s, 0) & 0xffffffff if re.fullmatch(r'-?0x[0-9A-Fa-f]+|-?\d+', s) else None


def emu(start, end, r9, base):
    # Both constructors only enter their initialization branch when r3 == 1.
    # The prologue copies it to r30; several descriptors use that value.
    mem, stack, reg = {}, {}, {'r9': r9, 'r3': 1}
    for a in range(start, end, 4):
        if a not in ins_txt:
            continue
        op, args = ins_txt[a]
        p = [x.strip() for x in args.split(',')]
        if op == 'lis':
            v = imm(p[1]); reg[p[0]] = (v << 16) & 0xffffffff if v is not None else None
        elif op == 'ori':
            v = imm(p[2]) if len(p) > 2 else None
            if v is not None:
                reg[p[0]] = ((reg.get(p[0]) or 0) | v) & 0xffffffff
        elif op == 'mr':
            reg[p[0]] = reg.get(p[1])
        elif op == 'li':
            v = imm(p[1])
            if v is not None:
                reg[p[0]] = v
        elif op == 'addi':
            for q in p[1:]:
                m = re.search(r'(?:dword_|unk_)([0-9A-F]+)', q)
                if m:
                    reg[p[0]] = int(m.group(1), 16); break
        elif op == 'lwz':
            m = re.search(r'var_([0-9A-F]+)\(r1\)', p[1])
            if m:
                reg[p[0]] = stack.get(m.group(1), 0)
        elif op == 'stw':
            m = re.search(r'var_([0-9A-F]+)\(r1\)', p[1])
            if m:
                stack[m.group(1)] = reg.get(p[0]) or 0
            else:
                m = re.search(r'(?:dword_|unk_)([0-9A-F]+)', p[1])
                if m:
                    mem[int(m.group(1), 16)] = reg.get(p[0]) or 0
        if p[0] == 'r9' and op not in ('stw', 'lwz'):
            reg['r9'] = r9
    return mem


memM = emu(0x571c4c, 0x574f80, 0x106D0610, 0x106D0610)
memF = emu(0x5549a4, 0x557ce8, 0x105C93D0, 0x105C93D0)


def field(mem, off):
    return mem.get(off, 0)


def build(mem, codes):
    d = field(mem, 0xC)
    n = field(mem, 0x8)
    desc = [(mem.get(d + 16 * i, 0), mem.get(d + 16 * i + 4, 0),
             mem.get(d + 16 * i + 8, 0), mem.get(d + 16 * i + 12, 0)) for i in range(n)]
    counts = (field(mem, 0x10), field(mem, 0x18), field(mem, 0x28), field(mem, 0x40))
    return desc, codes, counts


# Addresses stay absolute. The female struct starts 0x14 into its scratch region.
FEM_STRUCT = 0x105CAFFC
MALE_STRUCT = 0x106D2210
SF = {k: memF.get(FEM_STRUCT + 4 * k, 0) for k in range(24)}
SM = {k: memM.get(MALE_STRUCT + 4 * k, 0) for k in range(24)}
FEM_DESC = [(memF.get(SF[3] + 16 * i, 0), memF.get(SF[3] + 16 * i + 4, 0),
             memF.get(SF[3] + 16 * i + 8, 0), memF.get(SF[3] + 16 * i + 12, 0))
            for i in range(SF[2])]
MALE_DESC = [(memM.get(SM[3] + 16 * i, 0), memM.get(SM[3] + 16 * i + 4, 0),
              memM.get(SM[3] + 16 * i + 8, 0), memM.get(SM[3] + 16 * i + 12, 0))
             for i in range(SM[2])]
assert len(FEM_DESC) == 366, len(FEM_DESC)
assert len(MALE_DESC) == 364, len(MALE_DESC)

# Every address the evaluator can reach: its own bodies plus the helpers it calls.
HELPERS = [0x808BE4, 0x809B1C]          # getter, setter (intercepted by the Rust side)


def reachable(codes):
    addrs = set()
    for c in codes:
        # walk until the shared epilogue returns through lr with no further code
        for i in range(400):
            a = c + 4 * i
            w = word(a)
            if w == 0x4e800020:                     # blr
                addrs.add(a)
                break
            addrs.add(a)
            op = w >> 26
            if op in (18, 16) and (w & 1) == 0 and op == 18:
                li = w & 0x03fffffc
                if li & (1 << 25):
                    li -= 1 << 26
                tgt = a + li
                if not (min(codes) - 0x1000 <= tgt <= max(codes) + 0x1000):
                    break                            # tail call out of region
    return addrs


def emit_set(name, desc, codes, counts):
    lo, hi = min(codes) - 0x40, max(codes) + 0x40
    n = (hi - lo) // 4
    words = [word(lo + 4 * i) for i in range(n)]
    rows = ',\n    '.join('(0x%X, %d, %d, 0x%08X)' % d for d in desc)
    cw = ',\n    '.join(', '.join('0x%08X' % w for w in words[i:i + 8]) for i in range(0, len(words), 8))
    return f'''
/// {name}: {len(desc)} arguments, {len(codes)} formulas, code at 0x{lo:X}.
pub mod {name.lower()} {{
    pub const BASE: u32 = 0x{lo:X};
    pub const ANGLE_VECS: usize = {counts[0]};
    pub const TRANS_VECS: usize = {counts[1]};
    pub const SCALE_VECS: usize = {counts[2]};
    pub const SCALARS: usize = {counts[3]};
    pub const ENTRY: [u32; {len(codes)}] = [{', '.join('0x%X' % c for c in codes)}];
    pub const DESC: [(u32, u32, u32, u32); {len(desc)}] = [
    {rows},
    ];
    pub const CODE: [u32; {len(words)}] = [
    {cw},
    ];
}}
'''


# --- floating-point constants ----------------------------------------------
# The formulas load their thresholds and scales from .rodata. Collect every
# address they reach through `lis` + `lfs` and emit the contiguous block.
CONST_LO, CONST_HI = 0x10132BB0, 0x10135604


def const_words():
    n = (CONST_HI - CONST_LO) // 4 + 1
    o = v2o(CONST_LO)
    return list(struct.unpack_from('>%dI' % n, elf, o))


def handles(mem, sbase, counts=(23, 35, 29)):
    """Joint-handle hashes per channel: the first word of each 12-byte record
    at exprset+0x14 (angle), +0x1c (translation) and +0x44 (scale)."""
    S = {k: mem.get(sbase + 4 * k, 0) for k in range(20)}
    out = []
    for off, n in zip((5, 7, 17), counts):
        p = S[off]
        out.append([mem.get(p + 12 * i, 0) for i in range(n)] if p else [])
    return out


body = '''//! Compiled facial expression sets, extracted from the 1.86 debug executable.
//!
//! Generated by `tools/gen_face_eval.py`; do not edit by hand. The formulas are
//! the game's own PowerPC code, interpreted by `face_eval`.

#![allow(clippy::unreadable_literal)]
''' + emit_set('MALE', MALE_DESC, MALE_CODES, (SM[4], SM[6], SM[16], SM[10])) \
    + emit_set('FEMALE', FEM_DESC, FEMALE_CODES, (SF[4], SF[6], SF[16], SF[10])) + '''
/// Joint-handle hashes per channel, in the game's order: angle, translation,
/// scale. Each is `~CRC32` of the lower-cased bone name.
pub const MALE_HANDLES: [[u32; 35]; 3] = %s;
pub const FEMALE_HANDLES: [[u32; 35]; 3] = %s;
''' % (
        '[' + ', '.join('[' + ', '.join('0x%08X' % h for h in row) + (', 0' * (35 - len(row))) + ']' for row in handles(memM, MALE_STRUCT)) + ']',
        '[' + ', '.join('[' + ', '.join('0x%08X' % h for h in row) + (', 0' * (35 - len(row))) + ']' for row in handles(memF, FEM_STRUCT)) + ']',
    ) + '''
/// Float constants the formulas load from `.rodata`, as raw big-endian words.
pub const CONST_BASE: u32 = %d;
pub const CONST_WORDS: [u32; %d] = [
    %s,
];
''' % (CONST_LO, len(const_words()), ', '.join('0x%08X' % w for w in const_words()))

open(OUT, 'w', encoding='utf-8', newline='\n').write(body)
print('wrote', OUT, len(body), 'bytes')
