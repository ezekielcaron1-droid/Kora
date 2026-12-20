"""Tests des symboles de debug (`kora build -g` / `--debug`).

- PE32+ : table de symboles COFF en fin de fichier (PointerToSymbolTable /
  NumberOfSymbols, entrees de 18 octets, noms courts inline ou table de chaines).
- ELF64 : sections non-ALLOC .debug_abbrev / .debug_info / .debug_line (DWARF v4),
  .symtab / .strtab / .shstrtab et table d'en-tetes de sections ; l'image existante
  (PT_LOAD, p_filesz, octets hors en-tete) est strictement inchangee.

Sans `-g`, les sorties n'ont aucune table de debug (octet pour octet comme avant).
Les tests readelf / execution ELF ne s'executent que s'ils sont disponibles (Linux).
"""
import os
import shutil
import struct
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KORA = next(
    (p for p in (
        os.environ.get("KORA_BIN"),
        os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
        os.path.join(ROOT, "bin", "kora.exe"),
        os.path.join(ROOT, "kora", "target", "release", "kora"),
        os.path.join(ROOT, "bin", "kora"),
    ) if p and os.path.exists(p)),
    os.path.join(ROOT, "bin", "kora.exe"),
)

ELF_TEXT_VADDR = 0x401000
ELF_IMAGE_BASE = 0x400000

SRC = """fn add(a: i64, b: i64) -> i64
    let s = a + b
    return s

fn long_function_name(x: i64) -> i64
    return x * 2

fn main() !io
    print(add(2, 3))
    print(long_function_name(4))
"""

SRC_EXTERN = """extern "C"
    fn strlen(s: str) -> i64

fn twice(n: i64) -> i64
    return n * 2

fn main() !io !ffi
    let len = strlen("hello")
    print(twice(len))
"""

EXPECTED_OUT = "5\n8\n"
SECTION_NAMES = ["", ".text", ".rdata", ".bss", ".debug_abbrev", ".debug_info",
                 ".debug_line", ".symtab", ".strtab", ".shstrtab"]

results = {"pass": 0, "fail": 0}
failures = []


def check(name, cond, detail=""):
    if cond:
        results["pass"] += 1
        print(f"PASS {name:<28} | {detail}")
    else:
        results["fail"] += 1
        failures.append(name)
        print(f"FAIL {name:<28} | {detail}")


# --------------------------------------------------------------------------- outils
def uleb(data, p):
    v = 0
    shift = 0
    while True:
        b = data[p]
        p += 1
        v |= (b & 0x7F) << shift
        if not b & 0x80:
            return v, p
        shift += 7


def sleb(data, p):
    v = 0
    shift = 0
    while True:
        b = data[p]
        p += 1
        v |= (b & 0x7F) << shift
        shift += 7
        if not b & 0x80:
            if b & 0x40:
                v -= 1 << shift
            return v, p


def cstr(data, p):
    e = data.index(b"\0", p)
    return data[p:e].decode("utf-8", errors="replace"), e + 1


def align16(v):
    return (v + 15) & ~15


# --------------------------------------------------------------------------- PE / COFF
def parse_coff(data):
    ptr, nsyms = struct.unpack_from("<II", data, 0x8C)
    out = {"ptr": ptr, "nsyms": nsyms, "syms": [], "ok": False}
    if ptr == 0 or nsyms == 0:
        return out
    strtab_off = ptr + nsyms * 18
    if strtab_off + 4 > len(data):
        return out
    st_len, = struct.unpack_from("<I", data, strtab_off)
    out["strtab_off"] = strtab_off
    out["strtab_len"] = st_len
    out["end"] = strtab_off + st_len
    for i in range(nsyms):
        o = ptr + i * 18
        name = data[o:o + 8]
        if name[:4] == b"\0\0\0\0":
            soff, = struct.unpack_from("<I", name, 4)
            nm, _ = cstr(data, strtab_off + soff)
            kind = "long"
        else:
            nm = name.rstrip(b"\0").decode("ascii", errors="replace")
            kind = "short"
        value, sec, typ, sc, naux = struct.unpack_from("<IhHBB", data, o + 8)
        out["syms"].append({"name": nm, "kind": kind, "value": value, "section": sec,
                            "type": typ, "class": sc, "naux": naux})
    out["ok"] = True
    return out


# --------------------------------------------------------------------------- ELF
def parse_elf(data):
    e = {}
    e["phoff"] = struct.unpack_from("<Q", data, 32)[0]
    e["shoff"] = struct.unpack_from("<Q", data, 40)[0]
    e["phentsize"], e["phnum"], e["shentsize"], e["shnum"], e["shstrndx"] = struct.unpack_from("<HHHHH", data, 54)
    phdrs = []
    for i in range(e["phnum"]):
        o = e["phoff"] + i * e["phentsize"]
        phdrs.append(struct.unpack_from("<IIQQQQQQ", data, o))
    e["phdrs"] = phdrs
    if e["shoff"] == 0 or e["shnum"] == 0:
        e["sections"] = []
        return e
    raw = []
    for i in range(e["shnum"]):
        o = e["shoff"] + i * e["shentsize"]
        raw.append(struct.unpack_from("<IIQQQQIIQQ", data, o))
    shstr = raw[e["shstrndx"]]
    secs = []
    for i, sh in enumerate(raw):
        name = cstr(data, shstr[4] + sh[0])[0] if i else ""
        secs.append({"name": name, "type": sh[1], "flags": sh[2], "addr": sh[3], "offset": sh[4],
                     "size": sh[5], "link": sh[6], "info": sh[7], "align": sh[8], "entsize": sh[9]})
    e["sections"] = secs
    e["by_name"] = {s["name"]: s for s in secs if s["name"]}
    return e


def sec_bytes(data, sec):
    return data[sec["offset"]:sec["offset"] + sec["size"]]


def parse_symtab(data, elf):
    sym = elf["by_name"][".symtab"]
    strt = elf["by_name"][".strtab"]
    out = []
    for i in range(sym["size"] // 24):
        o = sym["offset"] + i * 24
        nm, info, other, shndx, val, sz = struct.unpack_from("<IBBHQQ", data, o)
        name = cstr(data, strt["offset"] + nm)[0] if nm else ""
        out.append({"name": name, "info": info, "shndx": shndx, "value": val, "size": sz})
    return out


def parse_debug_abbrev(sec):
    p = 0
    tables = {}
    while p < len(sec) and sec[p] != 0:
        code, p = uleb(sec, p)
        tag, p = uleb(sec, p)
        children = sec[p]
        p += 1
        attrs = []
        while sec[p] != 0 or sec[p + 1] != 0:
            at, p = uleb(sec, p)
            form, p = uleb(sec, p)
            attrs.append((at, form))
        p += 2
        tables[code] = {"tag": tag, "children": children, "attrs": attrs}
    return tables, p + 1


def parse_debug_info(sec, file_name):
    unit_len, = struct.unpack_from("<I", sec, 0)
    version, = struct.unpack_from("<H", sec, 4)
    abbrev_off, = struct.unpack_from("<I", sec, 6)
    addr_size = sec[10]
    p = 11
    code, p = uleb(sec, p)
    name, p = cstr(sec, p)
    comp_dir, p = cstr(sec, p)
    low, high = struct.unpack_from("<QQ", sec, p)
    p += 16
    stmt_list, = struct.unpack_from("<I", sec, p)
    p += 4
    return {"unit_len": unit_len, "version": version, "abbrev_off": abbrev_off, "addr_size": addr_size,
            "code": code, "name": name, "comp_dir": comp_dir, "low_pc": low, "high_pc": high,
            "stmt_list": stmt_list, "consumed": p, "total": 4 + unit_len}


def parse_debug_line(sec):
    unit_len, = struct.unpack_from("<I", sec, 0)
    end = 4 + unit_len
    version, = struct.unpack_from("<H", sec, 4)
    hdr_len, = struct.unpack_from("<I", sec, 6)
    p = 10
    h = {"version": version, "hdr_len": hdr_len, "unit_len": unit_len, "end": end}
    h["min_inst"] = sec[p]
    h["max_ops"] = sec[p + 1]
    h["default_is_stmt"] = sec[p + 2]
    h["line_base"] = struct.unpack_from("<b", sec, p + 3)[0]
    h["line_range"] = sec[p + 4]
    h["opcode_base"] = sec[p + 5]
    p += 6
    h["std_lens"] = list(sec[p:p + h["opcode_base"] - 1])
    p += h["opcode_base"] - 1
    dirs = []
    while sec[p] != 0:
        d, p = cstr(sec, p)
        dirs.append(d)
    p += 1
    files = []
    while sec[p] != 0:
        nm, p = cstr(sec, p)
        d, p = uleb(sec, p)
        m, p = uleb(sec, p)
        s, p = uleb(sec, p)
        files.append((nm, d, m, s))
    p += 1
    h["dirs"] = dirs
    h["files"] = files
    h["hdr_end"] = p
    assert p == 10 + hdr_len, (p, 10 + hdr_len)

    # Machine a etats DWARF v4
    min_inst, line_base, line_range, opbase = h["min_inst"], h["line_base"], h["line_range"], h["opcode_base"]
    default_stmt = bool(h["default_is_stmt"])
    addr, file, line, is_stmt = 0, 1, 1, default_stmt
    first_addr = None
    rows, sequences = [], 0
    while p < end:
        op = sec[p]
        p += 1
        if op == 0:
            ln, p = uleb(sec, p)
            sub = sec[p]
            p += 1
            if sub == 1:  # end_sequence
                rows.append({"addr": addr, "line": line, "end": True})
                sequences += 1
                addr, file, line, is_stmt = 0, 1, 1, default_stmt
            elif sub == 2:  # set_address
                addr, = struct.unpack_from("<Q", sec, p)
                p += 8
                if first_addr is None:
                    first_addr = addr
            else:
                p += ln - 1
        elif op == 1:  # copy
            rows.append({"addr": addr, "line": line, "end": False})
        elif op == 2:  # advance_pc
            v, p = uleb(sec, p)
            addr += v * min_inst
        elif op == 3:  # advance_line
            v, p = sleb(sec, p)
            line += v
        elif op == 4:  # set_file
            file, p = uleb(sec, p)
        elif op == 5:  # set_column
            _, p = uleb(sec, p)
        elif op == 6:  # negate_stmt
            is_stmt = not is_stmt
        elif op == 7:  # set_basic_block
            pass
        elif op == 8:  # const_add_pc
            addr += ((255 - opbase) // line_range) * min_inst
        elif op == 9:  # fixed_advance_pc
            addr += struct.unpack_from("<H", sec, p)[0]
            p += 2
        elif op <= 12:  # set_prologue_end, set_epilogue_begin, set_isa
            for _ in range(h["std_lens"][op - 1]):
                _, p = uleb(sec, p)
        else:
            adj = op - opbase
            addr += (adj // line_range) * min_inst
            line += line_base + (adj % line_range)
            rows.append({"addr": addr, "line": line, "end": False})
    h["rows"] = rows
    h["first_addr"] = first_addr
    h["sequences"] = sequences
    return h


def build(args):
    return subprocess.run([KORA, "build"] + args, capture_output=True, text=True, encoding="utf-8", errors="replace")


def run_exe(path):
    return subprocess.run([path], capture_output=True, text=True, timeout=30)


def main():
    if not os.path.exists(KORA):
        print(f"kora introuvable: {KORA}")
        return 1
    print(f"Compilateur : {KORA}")
    tmp = tempfile.mkdtemp(prefix="kora_debug_")
    src = os.path.join(tmp, "src.kora")
    with open(src, "w", encoding="utf-8", newline="\n") as f:
        f.write(SRC)
    src_ext = os.path.join(tmp, "ext.kora")
    with open(src_ext, "w", encoding="utf-8", newline="\n") as f:
        f.write(SRC_EXTERN)
    is_linux = sys.platform.startswith("linux")

    def readb(name):
        with open(os.path.join(tmp, name), "rb") as f:
            return f.read()

    # =================================================================== PE32+ / COFF
    pe = os.path.join(tmp, "a.exe")
    pe_g = os.path.join(tmp, "a_g.exe")
    pe_g2 = os.path.join(tmp, "a_g2.exe")
    pe_g3 = os.path.join(tmp, "a_g3.exe")
    # Cible explicite : sur l'hote Linux de la CI, la cible par defaut est ELF.
    r0 = build([src, "--target", "windows", "-o", pe])
    r1 = build([src, "-g", "--target", "windows", "-o", pe_g])
    r2 = build(["-g", src, "--target", "windows", "-o", pe_g2])
    r3 = build(["--debug", "--target", "windows", "-o", pe_g3, src])
    d0 = readb("a.exe")
    d1 = readb("a_g.exe")
    check("pe_build_rc", r0.returncode == 0 and r1.returncode == 0 and r2.returncode == 0 and r3.returncode == 0,
          f"rc={r0.returncode},{r1.returncode},{r2.returncode},{r3.returncode} | {r1.stdout.strip()[:80]}")

    c0 = parse_coff(d0)
    c1 = parse_coff(d1)
    check("pe_no_debug_untouched", c0["ptr"] == 0 and c0["nsyms"] == 0, f"ptr={c0['ptr']} nsyms={c0['nsyms']}")
    check("pe_debug_header", c1["ptr"] == len(d0) and c1["ptr"] % 8 == 0 and c1["nsyms"] == 3,
          f"ptr={c1['ptr']} (fin sections={len(d0)}) nsyms={c1['nsyms']}")

    names = [s["name"] for s in c1.get("syms", [])]
    kinds = {s["name"]: s["kind"] for s in c1.get("syms", [])}
    check("pe_debug_names", names == ["add", "long_function_name", "main"] and kinds.get("long_function_name") == "long" and kinds.get("add") == "short",
          f"{names} | kinds={kinds}")
    ok = len(c1.get("syms", [])) == 3 and all(
        s["section"] == 1 and s["type"] == 0x20 and s["class"] == 2 and s["naux"] == 0 for s in c1["syms"])
    check("pe_debug_symbol_fields", ok, "; ".join(f"{s['name']}:{s['value']}" for s in c1.get("syms", [])))

    # Value = offset dans .text ; fonctions contigues et non vides, dans .text
    text_vsize, = struct.unpack_from("<I", d1, 0x188 + 8)
    syms = c1.get("syms", [])
    vals = [s["value"] for s in syms]
    ok = bool(syms) and vals[0] > 0 and all(vals[i] < vals[i + 1] for i in range(len(vals) - 1)) and all(v < text_vsize for v in vals)
    check("pe_debug_values_in_text", ok, f"text_vsize={text_vsize} values={[s['value'] for s in syms]}")

    # Table de chaines : taille en tete, chaine longue NUL-terminee, fin exacte du fichier
    st_ok = False
    if c1.get("ok"):
        st_off = c1["strtab_off"]
        st_len = c1["strtab_len"]
        body = d1[st_off + 4:st_off + st_len]
        st_ok = (st_len == 4 + len(b"long_function_name\0") and body == b"long_function_name\0"
                 and c1["end"] == len(d1) and c1["ptr"] + c1["nsyms"] * 18 == st_off)
    check("pe_debug_string_table", st_ok,
          f"strtab_off={c1.get('strtab_off')} len={c1.get('strtab_len')} fin={c1.get('end')} fichier={len(d1)}")

    # Le PE -g s'execute comme le PE normal
    if sys.platform == "win32":
        e0 = run_exe(pe)
        e1 = run_exe(pe_g)
        check("pe_debug_runs", e0.returncode == 0 and e1.returncode == 0 and e0.stdout == EXPECTED_OUT and e1.stdout == EXPECTED_OUT,
              f"sans -g: rc={e0.returncode} {e0.stdout!r} | avec -g: rc={e1.returncode} {e1.stdout!r}")
    else:
        print("SKIP pe_debug_runs                  | execution PE non disponible sur cet hote")

    check("pe_debug_flag_positions", d1 == readb("a_g2.exe") == readb("a_g3.exe") and len(d1) > len(d0),
          f"-g avant fichier et --debug identiques | {len(d0)} -> {len(d1)} octets")
    check("pe_debug_cli_message", "symboles COFF" in r1.stdout and "symboles COFF" not in r0.stdout,
          f"{r1.stdout.strip()[-60:]}")

    # =================================================================== ELF64 / DWARF
    elf = os.path.join(tmp, "a.elf")
    elf_g = os.path.join(tmp, "a_g.elf")
    re0 = build([src, "--target", "linux", "-o", elf])
    re1 = build([src, "--target", "linux", "-g", "-o", elf_g])
    e0 = readb("a.elf")
    e1 = readb("a_g.elf")
    check("elf_build_rc", re0.returncode == 0 and re1.returncode == 0 and "symboles DWARF" in re1.stdout and "DWARF" not in re0.stdout,
          f"rc={re0.returncode},{re1.returncode} | {re1.stdout.strip()[-55:]}")

    p0 = parse_elf(e0)
    p1 = parse_elf(e1)
    check("elf_no_debug_untouched", p0["shoff"] == 0 and p0["shnum"] == 0 and p0["shstrndx"] == 0 and p0["phnum"] == 1 and len(p0["phdrs"]) == 1,
          f"e_shoff={p0['shoff']} e_shnum={p0['shnum']} e_phnum={p0['phnum']} (statique)")

    secs1 = p1["sections"]
    snames = [s["name"] for s in secs1]
    check("elf_debug_section_names", snames == SECTION_NAMES and p1["shstrndx"] == 9 and p1["shnum"] == 10 and p1["shentsize"] == 64,
          f"e_shnum={p1['shnum']} e_shstrndx={p1['shstrndx']} noms={snames[1:]}")
    check("elf_debug_shdr_bounds", p1["shoff"] % 8 == 0 and p1["shoff"] + p1["shnum"] * 64 == len(e1),
          f"e_shoff={p1['shoff']} fin={p1['shoff'] + p1['shnum'] * 64} fichier={len(e1)}")

    S = p1.get("by_name", {})
    ok = (S[".text"]["type"] == 1 and S[".text"]["flags"] == 0x6 and S[".text"]["addr"] == ELF_TEXT_VADDR and S[".text"]["offset"] == 0x1000
          and S[".rdata"]["type"] == 1 and S[".rdata"]["flags"] == 0x2
          and S[".bss"]["type"] == 8 and S[".bss"]["flags"] == 0x3
          and S[".symtab"]["type"] == 2 and S[".symtab"]["link"] == 8 and S[".symtab"]["info"] == 1 and S[".symtab"]["entsize"] == 24
          and S[".strtab"]["type"] == 3 and S[".shstrtab"]["type"] == 3
          and all(S[n]["size"] > 0 for n in SECTION_NAMES[1:])
          and S[".symtab"]["size"] % 24 == 0)
    check("elf_debug_section_attrs", ok,
          f".text={S['.text']['size']} .rdata={S['.rdata']['size']} .symtab={S['.symtab']['size']} .debug_info={S['.debug_info']['size']}")

    # Sections de debug non-ALLOC, hors segment PT_LOAD, adresses .rdata/.bss coherentes
    load1 = [p for p in p1["phdrs"] if p[0] == 1]
    p_filesz = load1[0][5] if len(load1) == 1 else 0
    dbg_names = [".debug_abbrev", ".debug_info", ".debug_line", ".symtab", ".strtab", ".shstrtab"]
    ok = all(S[n]["flags"] == 0 and S[n]["addr"] == 0 and S[n]["offset"] >= p_filesz for n in dbg_names)
    ok = ok and S[".rdata"]["addr"] == ELF_TEXT_VADDR + align16(S[".text"]["size"])
    ok = ok and S[".rdata"]["offset"] == 0x1000 + align16(S[".text"]["size"])
    ok = ok and S[".bss"]["addr"] == S[".rdata"]["addr"] + align16(S[".rdata"]["size"])
    ok = ok and S[".bss"]["offset"] == S[".bss"]["addr"] - ELF_IMAGE_BASE
    lo = min(S[n]["offset"] for n in dbg_names)
    ok = ok and p_filesz <= lo
    check("elf_debug_nonalloc_layout", ok,
          f"p_filesz={p_filesz} premier offset debug={lo} .rdata@{S['.rdata']['addr']:#x} .bss@{S['.bss']['addr']:#x}")

    # Le debut du fichier avec -g est identique a l'image sans -g (hors e_shoff/e_shnum/e_shstrndx)
    same = len(e1) > len(e0) and all(
        e1[i] == e0[i] for i in range(len(e0)) if not (40 <= i < 48 or 60 <= i < 64))
    hdr_ok = struct.unpack_from("<Q", e0, 40)[0] == 0 and e1[40:48] == struct.pack("<Q", p1["shoff"])
    check("elf_debug_prefix_preserved", same and hdr_ok and p0["phnum"] == p1["phnum"],
          f"{len(e0)} octets image identiques, +{len(e1) - len(e0)} octets de debug")

    # ---- .symtab / .strtab
    st = parse_symtab(e1, p1)
    st_names = [s["name"] for s in st]
    ok = (len(st) == 4 and st[0]["name"] == "" and all(x == 0 for x in st[0].values() if isinstance(x, int))
          and st_names[1:] == ["add", "long_function_name", "main"])
    check("elf_debug_symtab_names", ok, f"{len(st)} entrees : {st_names[1:]}")
    txt = S[".text"]
    ok = all(s["info"] == 0x12 and s["shndx"] == 1 for s in st[1:])
    ok = ok and all(txt["addr"] <= s["value"] < txt["addr"] + txt["size"] and s["size"] > 0 for s in st[1:])
    ok = ok and all(st[i]["value"] + st[i]["size"] == st[i + 1]["value"] for i in range(1, len(st) - 1))
    check("elf_debug_symtab_fields", ok,
          "; ".join(f"{s['name']}@{s['value']:#x}+{s['size']}" for s in st[1:]))
    rng = {s["name"]: (s["value"], s["value"] + s["size"]) for s in st[1:]}

    # ---- .debug_abbrev
    ab, ab_end = parse_debug_abbrev(sec_bytes(e1, S[".debug_abbrev"]))
    t1 = ab.get(1, {})
    ok = (list(ab.keys()) == [1] and t1.get("tag") == 0x11 and t1.get("children") == 0
          and t1.get("attrs") == [(0x03, 0x08), (0x1b, 0x08), (0x11, 0x01), (0x12, 0x01), (0x10, 0x17)]
          and ab_end == len(sec_bytes(e1, S[".debug_abbrev"])))
    check("elf_debug_abbrev", ok, f"tag={t1.get('tag'):#x} attrs={t1.get('attrs')}")

    # ---- .debug_info
    di = parse_debug_info(sec_bytes(e1, S[".debug_info"]), "src.kora")
    ok = (di["version"] == 4 and di["abbrev_off"] == 0 and di["addr_size"] == 8 and di["code"] == 1
          and di["name"] == "src.kora" and di["comp_dir"] == "."
          and di["low_pc"] == txt["addr"] and di["high_pc"] == txt["addr"] + txt["size"]
          and di["stmt_list"] == 0 and di["consumed"] == di["total"] == S[".debug_info"]["size"]
          and S[".debug_info"]["size"] == di["total"])
    check("elf_debug_info", ok,
          f"v{di['version']} name={di['name']} comp_dir={di['comp_dir']} low={di['low_pc']:#x} high={di['high_pc']:#x} stmt_list={di['stmt_list']}")

    # ---- .debug_line
    dl = parse_debug_line(sec_bytes(e1, S[".debug_line"]))
    ok = (dl["version"] == 4 and dl["min_inst"] == 1 and dl["max_ops"] == 1 and dl["default_is_stmt"] == 1
          and dl["line_base"] == -5 and dl["line_range"] == 14 and dl["opcode_base"] == 13
          and dl["std_lens"] == [0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1]
          and dl["dirs"] == [] and dl["files"] == [("src.kora", 0, 0, 0)] and dl["end"] == len(sec_bytes(e1, S[".debug_line"])))
    check("elf_debug_line_header", ok, f"v{dl['version']} hdr={dl['hdr_len']} files={dl['files']} prog={dl['end'] - dl['hdr_end']} octets")

    rows = [r for r in dl["rows"] if not r["end"]]
    ends = [r for r in dl["rows"] if r["end"]]
    row_lines = [r["line"] for r in rows]
    row_addrs = [r["addr"] for r in rows]
    ok = (dl["first_addr"] == txt["addr"] and len(rows) == 5 and len(ends) == 1 and dl["sequences"] == 1
          and row_lines == [2, 3, 6, 9, 10] and row_addrs == sorted(row_addrs) and len(set(row_addrs)) == len(row_addrs)
          and all(txt["addr"] <= a < txt["addr"] + txt["size"] for a in row_addrs)
          and ends[0]["addr"] > row_addrs[-1] and ends[0]["addr"] <= txt["addr"] + txt["size"])
    check("elf_debug_line_rows", ok, f"set_address={dl['first_addr']:#x} rows={list(zip(row_lines, [hex(a) for a in row_addrs]))}")

    def within(r, fn):
        lo_, hi_ = rng[fn]
        return lo_ <= r["addr"] < hi_

    ok = (all(within(r, "add") for r in rows if r["line"] in (2, 3))
          and all(within(r, "long_function_name") for r in rows if r["line"] == 6)
          and all(within(r, "main") for r in rows if r["line"] in (9, 10)))
    check("elf_debug_lines_match_functions", ok,
          "; ".join(f"L{r['line']}@{r['addr']:#x}" for r in rows))

    # ---- ELF dynamique (extern "C") : memes sections, phdrs dynamiques conserves
    elf_d0 = os.path.join(tmp, "d.elf")
    elf_d1 = os.path.join(tmp, "d_g.elf")
    rd0 = build([src_ext, "--target", "linux", "-o", elf_d0])
    rd1 = build([src_ext, "--target", "linux", "-g", "-o", elf_d1])
    dd0, dd1 = readb("d.elf"), readb("d_g.elf")
    pd0, pd1 = parse_elf(dd0), parse_elf(dd1)
    SD = pd1.get("by_name", {})
    ok = (rd0.returncode == 0 and rd1.returncode == 0 and pd0["phnum"] == 5 and pd1["phnum"] == 5
          and pd0["shnum"] == 0 and pd1["shnum"] == 10 and [s["name"] for s in pd1["sections"]] == SECTION_NAMES
          and all(SD[n]["flags"] == 0 and SD[n]["addr"] == 0 for n in dbg_names))
    # Le prefixe (tables dynamiques comprises) est inchange
    same_d = len(dd1) > len(dd0) and all(
        dd1[i] == dd0[i] for i in range(len(dd0)) if not (40 <= i < 48 or 60 <= i < 64))
    st_d = parse_symtab(dd1, pd1)
    rd = {s["name"]: (s["value"], s["size"]) for s in st_d[1:]}
    dl_d = parse_debug_line(sec_bytes(dd1, SD[".debug_line"]))
    rows_d = [r for r in dl_d["rows"] if not r["end"]]
    # Lignes de ext.kora : 5 = `return n * 2` (dans twice), 8 = `let len = ...`, 9 = `print(...)` (dans main)
    di_d = parse_debug_info(sec_bytes(dd1, SD[".debug_info"]), "ext.kora")
    ok = ok and same_d and list(rd.keys()) == ["twice", "main"] and di_d["name"] == "ext.kora"
    ok = ok and di_d["low_pc"] == SD[".text"]["addr"] and di_d["high_pc"] == SD[".text"]["addr"] + SD[".text"]["size"]
    ok = ok and all(rd["twice"][0] <= r["addr"] < rd["twice"][0] + rd["twice"][1] for r in rows_d if r["line"] == 5)
    ok = ok and all(rd["main"][0] <= r["addr"] < rd["main"][0] + rd["main"][1] for r in rows_d if r["line"] in (8, 9))
    ok = ok and [r["line"] for r in rows_d] == [5, 8, 9]
    check("elf_debug_dynamic_extern", ok,
          f"phnum={len(pd1['phdrs'])} shnum={pd1['shnum']} syms={list(rd.keys())} rows={[r['line'] for r in rows_d]} prefix_inchange={same_d}")

    # =================================================================== readelf / execution (Linux)
    readelf = shutil.which("readelf")
    if readelf:
        def rf(args):
            return subprocess.run([readelf] + args, capture_output=True, text=True, encoding="utf-8", errors="replace")

        r = rf(["-S", elf_g])
        sec_ok = r.returncode == 0 and all(n in r.stdout for n in dbg_names) and "Error" not in r.stderr
        check("readelf_sections", sec_ok, (r.stderr.strip().splitlines() or [""])[0][:70])

        r = rf(["--debug-dump=info", elf_g])
        info_ok = (r.returncode == 0 and "DW_TAG_compile_unit" in r.stdout and "DW_AT_name" in r.stdout
                   and "src.kora" in r.stdout and "DW_AT_stmt_list" in r.stdout and "DW_AT_high_pc" in r.stdout
                   and "Error" not in r.stderr and "Warning" not in r.stderr)
        check("readelf_debug_info", info_ok, (r.stderr.strip().splitlines() or [""])[0][:70] or "DW_TAG_compile_unit + src.kora")

        r = rf(["--debug-dump=decodedline", elf_g])
        out = r.stdout
        line_ok = (r.returncode == 0 and "src.kora" in out and "Error" not in r.stderr
                   and " 2 " in out and " 9 " in out and "0x401" in out and " 10 " in out)
        check("readelf_decodedline", line_ok, (r.stderr.strip().splitlines() or [""])[0][:70] or f"{len(out.splitlines())} lignes")

        r = rf(["-s", elf_g])
        sym_ok = (r.returncode == 0 and all(n in r.stdout for n in ("add", "long_function_name", "main"))
                  and "FUNC" in r.stdout and "SECTION" in r.stdout and ".text" in r.stdout and "Error" not in r.stderr)
        check("readelf_symbols", sym_ok, (r.stderr.strip().splitlines() or [""])[0][:70] or "FUNC add/long_function_name/main dans .text")

        r = rf(["-l", elf_g])
        check("readelf_segments", r.returncode == 0 and "LOAD" in r.stdout and "Error" not in r.stderr,
              (r.stderr.strip().splitlines() or [""])[0][:70] or "PT_LOAD ok")
    else:
        print("SKIP readelf_*                      | readelf introuvable (valide en CI Linux)")

    if is_linux:
        for label, path, expected in (("elf_debug_runs", elf_g, EXPECTED_OUT), ("elf_dynamic_debug_runs", elf_d1, "10\n")):
            try:
                x = run_exe(path)
                check(label, x.returncode == 0 and x.stdout == expected, f"rc={x.returncode} {x.stdout!r}")
            except Exception as ex:  # noqa: BLE001
                check(label, False, repr(ex)[:70])
    else:
        print("SKIP elf_debug_runs                 | execution ELF non disponible sur cet hote (valide en CI Linux)")

    # Nettoyage
    shutil.rmtree(tmp, ignore_errors=True)
    print(f"\nResultat debug: {results['pass']} PASS, {results['fail']} FAIL")
    if failures:
        print("Echecs : " + ", ".join(failures))
    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())
