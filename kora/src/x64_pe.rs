use std::collections::HashMap;

use crate::ast::*;

const IMAGE_BASE: u64 = 0x0000_0001_4000_0000;
const FILE_ALIGN: usize = 0x200;
const SECT_ALIGN: usize = 0x1000;
const TEXT_RVA: usize = 0x1000;

const STDOUT_BUF_SIZE: usize = 16384;
const BSS_HANDLE_OFF: usize = 0;
const BSS_LEN_OFF: usize = 8;
const BSS_BUF_OFF: usize = 16;
/// Compteur horodatage relevé au démarrage : sert de base à `clock_ms`.
/// (PE : GetTickCount64 en ms ; ELF : CLOCK_MONOTONIC en ns, converti en ms.)
const BSS_START_TICK_OFF: usize = 16 + STDOUT_BUF_SIZE;
/// Profondeur d'appel courante (compteur 64 bits) : plafonnée à `MAX_CALL_DEPTH`,
/// comme la VM, pour paniquer proprement (rc 101) au lieu de déborder la pile native.
const BSS_CALL_DEPTH_OFF: usize = BSS_START_TICK_OFF + 8;
pub const BSS_TOTAL_SIZE: usize = 32 + STDOUT_BUF_SIZE;
/// Profondeur d'appel maximale, alignée sur `vm::MAX_CALL_DEPTH`.
const MAX_CALL_DEPTH: i64 = 10_000;

const IMP_EXIT_PROCESS: usize = 0;
const IMP_GET_STD_HANDLE: usize = 1;
const IMP_WRITE_FILE: usize = 2;
const IMP_VIRTUAL_ALLOC: usize = 3;
const IMP_VIRTUAL_FREE: usize = 4;
const IMP_GET_TICK_COUNT64: usize = 5;
const IMP_SLEEP: usize = 6;
const IMP_GET_COMMAND_LINE_A: usize = 7;
const IMP_CREATE_FILE_A: usize = 8;
const IMP_READ_FILE: usize = 9;
const IMP_GET_FILE_SIZE: usize = 10;
const IMP_CLOSE_HANDLE: usize = 11;
const IMP_GET_FILE_ATTRIBUTES_A: usize = 12;
const IMP_GET_ENV_VAR_A: usize = 13;
const IMP_DELETE_FILE_A: usize = 14;
#[allow(dead_code)]
const IMP_GET_MODULE_HANDLE_A: usize = 15;
const IMP_SET_CONSOLE_OUTPUT_CP: usize = 16;

const KERNEL32_IMPORTS: [&str; 17] = [
    "ExitProcess",
    "GetStdHandle",
    "WriteFile",
    "VirtualAlloc",
    "VirtualFree",
    "GetTickCount64",
    "Sleep",
    "GetCommandLineA",
    "CreateFileA",
    "ReadFile",
    "GetFileSize",
    "CloseHandle",
    "GetFileAttributesA",
    "GetEnvironmentVariableA",
    "DeleteFileA",
    "GetModuleHandleA",
    "SetConsoleOutputCP",
];

/// GUI / fenêtres (Windows uniquement). Importées dans la table d'imports du PE,
/// mais résolues par le loader seulement si le programme les utilise réellement.
const USER32_IMPORTS: [&str; 27] = [
    "RegisterClassExA",
    "CreateWindowExA",
    "ShowWindow",
    "UpdateWindow",
    "GetMessageA",
    "TranslateMessage",
    "DispatchMessageA",
    "DefWindowProcA",
    "SendMessageA",
    "GetWindowTextLengthA",
    "GetWindowTextA",
    "SetWindowTextA",
    "CreateMenu",
    "CreatePopupMenu",
    "AppendMenuA",
    "SetMenu",
    "PostQuitMessage",
    "LoadCursorA",
    "MessageBoxA",
    "SetFocus",
    "MoveWindow",
    "GetClientRect",
    "GetWindowLongPtrA",
    "SetWindowLongPtrA",
    "DestroyWindow",
    "GetSystemMetrics",
    "EnableWindow",
];

/// GDI (police par défaut des contrôles).
const GDI32_IMPORTS: [&str; 1] = ["GetStockObject"];

/// Dialogues système Ouvrir / Enregistrer sous.
const COMDLG32_IMPORTS: [&str; 2] = ["GetOpenFileNameA", "GetSaveFileNameA"];

const USER32_SLOT0: usize = KERNEL32_IMPORTS.len();
const GDI32_SLOT0: usize = USER32_SLOT0 + USER32_IMPORTS.len();
const COMDLG32_SLOT0: usize = GDI32_SLOT0 + GDI32_IMPORTS.len();
#[allow(dead_code)]
const TOTAL_IMPORTS: usize = COMDLG32_SLOT0 + COMDLG32_IMPORTS.len();

/// Résout le nom d'une fonction Win32 importée vers son slot IAT global.
/// Retourne `(slot, est_gui)` ; `est_gui` indique un import hors kernel32.
fn win32_slot(name: &str) -> Option<(usize, bool)> {
    if let Some(i) = KERNEL32_IMPORTS.iter().position(|n| *n == name) {
        return Some((i, false));
    }
    if let Some(i) = USER32_IMPORTS.iter().position(|n| *n == name) {
        return Some((USER32_SLOT0 + i, true));
    }
    if let Some(i) = GDI32_IMPORTS.iter().position(|n| *n == name) {
        return Some((GDI32_SLOT0 + i, true));
    }
    if let Some(i) = COMDLG32_IMPORTS.iter().position(|n| *n == name) {
        return Some((COMDLG32_SLOT0 + i, true));
    }
    None
}



fn align_up(val: usize, align: usize) -> usize {
    (val + align - 1) & !(align - 1)
}

/// Exact Hacker's Delight signed 64-bit magic multiplier for division by `d >= 2`.
/// Returns `(m, s, add_x)` where:
///   let mut q = ((x as i128 * m as i128) >> 64) as i64;
///   if add_x { q = q.wrapping_add(x); }
///   q >>= s;
///   q = q.wrapping_add(((x as u64) >> 63) as i64);
/// equals `x / d` for ALL `x: i64`!
fn magic_s64(d: i64) -> (i64, u8, bool) {
    debug_assert!(d >= 2);
    let two63: u128 = 1u128 << 63;
    let du = d as u128;
    let anc = two63 - 1 - ((two63 - 1) % du);
    let mut p: u32 = 63;
    let mut q1 = two63 / anc;
    let mut r1 = two63 - q1 * anc;
    let mut q2 = two63 / du;
    let mut r2 = two63 - q2 * du;
    loop {
        p += 1;
        q1 <<= 1;
        r1 <<= 1;
        if r1 >= anc {
            q1 += 1;
            r1 -= anc;
        }
        q2 <<= 1;
        r2 <<= 1;
        if r2 >= du {
            q2 += 1;
            r2 -= du;
        }
        let delta = du - r2;
        if !(q1 < delta || (q1 == delta && r1 == 0)) {
            break;
        }
    }
    let mag = (q2 + 1) as u64;
    let m = mag as i64;
    let s = (p - 64) as u8;
    let add_x = m < 0;
    (m, s, add_x)
}

#[derive(Clone)]
struct PendingReloc {
    /// Byte offset inside `.text` of the 4-byte disp32 to patch
    patch_offset: usize,
    /// Offset of the next instruction inside `.text`
    next_insn_offset: usize,
    target: RelocTarget,
}

#[derive(Clone)]
enum RelocTarget {
    IatSlot(usize),
    StrData(usize), // offset inside `.rdata` string pool
    BssOff(usize),  // offset inside `.bss` section
    Fn(String),
    FlushStdoutHelper,
    PrintStrHelper,
    PrintI64Helper,
    PrintF64Helper,
    ArgCountHelper,
    ArgIntHelper,
    ArgStrHelper,
    StrLenHelper,
    StrEqHelper,
    StrConcatHelper,
    StrContainsHelper,
    StrSliceHelper,
    StrToIntHelper,
    IntToStrHelper,
    PrintCstrHelper,
    FileExistsHelper,
    DeleteFileHelper,
    EnvGetHelper,
    InputHelper,
    ReadFileHelper,
    WriteFileHelper,
    ExpF64Helper,
    LnF64Helper,
    PowF64Helper,
    FloorF64Helper,
    SinF64Helper,
    CosF64Helper,
    StrCmpHelper,
    StrFindHelper,
    StrStartsHelper,
    StrEndsHelper,
    StrUpperHelper,
    StrLowerHelper,
    StrTrimHelper,
    StrRepeatHelper,
    StrCharHelper,
    StrCodeHelper,
    StrFromCodeHelper,
    PanicOob,
    PanicDiv0,
    PanicAlloc,
    PanicRequires,
    PanicStackOverflow,
    #[allow(dead_code)]
    CodeOffset(usize),
}

struct StrLit {
    offset_in_pool: usize,
    len: usize,
}

#[derive(Clone)]
struct LoopCtx {
    break_patches: Vec<usize>,
    continue_patches: Vec<usize>,
}

const CALLEE_SAVED_REGS: [u8; 7] = [3, 12, 13, 14, 15, 6, 7]; // rbx, r12, r13, r14, r15, rsi, rdi

fn rex(w: u8, r: u8, x: u8, b: u8) -> u8 {
    0x40 | (w << 3) | (r << 2) | (x << 1) | b
}

struct Codegen<'a> {
    structs: HashMap<String, &'a StructDef>,
    fn_defs: HashMap<String, &'a FnDef>,
    code: Vec<u8>,
    relocs: Vec<PendingReloc>,
    fn_offsets: HashMap<String, usize>,
    flush_stdout_offset: usize,
    print_str_offset: usize,
    print_i64_offset: usize,
    print_f64_offset: usize,
    arg_count_offset: usize,
    arg_int_offset: usize,
    arg_str_offset: usize,
    str_len_offset: usize,
    str_eq_offset: usize,
    str_concat_offset: usize,
    str_contains_offset: usize,
    str_slice_offset: usize,
    str_to_int_offset: usize,
    int_to_str_offset: usize,
    print_cstr_offset: usize,
    file_exists_offset: usize,
    delete_file_offset: usize,
    env_get_offset: usize,
    input_offset: usize,
    read_file_offset: usize,
    write_file_offset: usize,
    exp_f64_offset: usize,
    ln_f64_offset: usize,
    pow_f64_offset: usize,
    floor_f64_offset: usize,
    sin_f64_offset: usize,
    cos_f64_offset: usize,
    str_cmp_offset: usize,
    str_find_offset: usize,
    str_starts_offset: usize,
    str_ends_offset: usize,
    str_upper_offset: usize,
    str_lower_offset: usize,
    str_trim_offset: usize,
    str_repeat_offset: usize,
    str_char_offset: usize,
    str_code_offset: usize,
    str_from_code_offset: usize,
    panic_oob_offset: usize,
    panic_div0_offset: usize,
    panic_alloc_offset: usize,
    panic_requires_offset: usize,
    panic_stack_offset: usize,
    str_pool: Vec<u8>,
    str_map: HashMap<String, StrLit>,
    // Current function state
    current_fn_name: String,
    current_fn_params: Vec<String>,
    current_fn_ret: Type,
    current_fn_body_off: usize,
    inline_depth: usize,
    locals: HashMap<String, (i32, Type)>, // rbp offset (negative), type
    var_regs: HashMap<String, u8>,        // local var -> callee-saved GPR encoding
    var_xmm: HashMap<String, u8>,         // local f64 var -> callee-saved XMM (6..=15)
    saved_xmms: Vec<(u8, i32)>,           // (xmm_reg, rbp_disp32) saved in prologue
    hot_vars: Vec<String>,                // pre-ranked hot variable names for current fn
    saved_regs: Vec<u8>,                  // callee-saved regs pushed in prologue
    next_local_offset: i32,
    epilogue_patches: Vec<usize>,
    loops: Vec<LoopCtx>,
    max_frame_size: i32,
    max_outgoing_args: usize,
    frame_size_patch: usize,
    // For table[T] struct field info
    table_base_slots: HashMap<String, (String, i32, i32)>, // var -> (struct_name, ptr_array_slot, len_slot)
    // For vec[T] bounds checking (var -> len_slot)
    vec_len_slots: HashMap<String, i32>,
    // Hot vec[T] lengths pinned into dedicated callee-saved GPRs (var -> reg)
    vec_len_regs: HashMap<String, u8>,
    // Locally allocated VirtualAlloc buffers to auto-free (RAII) on function exit
    /// (variable name, stack slot, has 8-byte length header before the data pointer)
    owned_allocs: Vec<(String, i32, bool)>,
    // Value-range narrowing: vec[i64] proven to only hold {0, 1} stored as 1-byte u8[]
    narrow_u8_vecs: std::collections::HashSet<String>,
    // Flow-local proven in-bounds (arr_name, idx_var) since last write/branch/label
    checked_indices: std::collections::HashSet<(String, String)>,
    // Statement-local proven in-bounds (arr_name, canonical_index_expr_key) from a hoisted window check
    checked_expr_indices: std::collections::HashSet<(String, String)>,
    // Immutable integer constants: top-level `let name = Int(k)` never reassigned or shadowed
    const_ints: HashMap<String, i64>,
    // Constantes de premier niveau (entiers evalues a la compilation) utilisables dans toutes les fonctions.
    global_consts: HashMap<String, i64>,
    // True as soon as a Win32 import outside kernel32 (user32/gdi32/comdlg32) is used.
    // Selects the WINDOWS GUI subsystem in the PE header instead of CUI (console).
    uses_gui: bool,
    // Import Win32 réellement référencés par le code (appelés via emit_call_iat).
    // Seuls ceux-ci sont émis dans la table d'imports : les binaires console gardent
    // exactement leurs imports kernel32 d'origine (aucune DLL GUI chargée inutilement).
    used_imports: Vec<bool>,
    // Cible Linux (ELF x86-64) : l'IAT pointe sur les shims syscall du module
    // `elf_linux` et `win(...)` (FFI Win32) est refusé à la compilation.
    linux: bool,
    // Fonctions declarees `extern "C"` (FFI C portable) : slot logique TOTAL_IMPORTS + i.
    externs: Vec<ExternInfo>,
    // Symboles de debug (`kora build -g` / `--debug`).
    debug: bool,
    debug_file: String,
    // (offset dans .text, ligne source 1-based) par statement (hors inlining).
    line_entries: Vec<(usize, u32)>,
    // (nom, offset dans .text, taille) de chaque fonction.
    fn_ranges: Vec<(String, usize, usize)>,
}

#[derive(Clone)]
struct ExternInfo {
    name: String,
    dll: String,
    nparams: usize,
    ret_bool: bool,
    ret_unit: bool,
}

impl<'a> Codegen<'a> {
    fn new(program: &'a Program, linux: bool) -> Self {
        let mut structs = HashMap::new();
        for s in &program.structs {
            structs.insert(s.name.clone(), s);
        }
        let mut fn_defs = HashMap::new();
        for f in &program.functions {
            fn_defs.insert(f.name.clone(), f);
        }
        let externs: Vec<ExternInfo> = program
            .externs
            .iter()
            .map(|e| ExternInfo {
                name: e.name.clone(),
                dll: e.lib.clone().unwrap_or_else(|| "ucrtbase.dll".to_string()),
                nparams: e.params.len(),
                ret_bool: matches!(e.ret_ty, Type::Bool),
                ret_unit: matches!(e.ret_ty, Type::Unit),
            })
            .collect();
        Self {
            structs,
            fn_defs,
            code: Vec::with_capacity(4096),
            relocs: Vec::new(),
            fn_offsets: HashMap::new(),
            flush_stdout_offset: 0,
            print_str_offset: 0,
            print_i64_offset: 0,
            print_f64_offset: 0,
            arg_count_offset: 0,
            arg_int_offset: 0,
            arg_str_offset: 0,
            str_len_offset: 0,
            str_eq_offset: 0,
            str_concat_offset: 0,
            str_contains_offset: 0,
            str_slice_offset: 0,
            str_to_int_offset: 0,
            int_to_str_offset: 0,
            print_cstr_offset: 0,
            file_exists_offset: 0,
            delete_file_offset: 0,
            env_get_offset: 0,
            input_offset: 0,
            read_file_offset: 0,
            write_file_offset: 0,
            exp_f64_offset: 0,
            ln_f64_offset: 0,
            pow_f64_offset: 0,
            floor_f64_offset: 0,
            sin_f64_offset: 0,
            cos_f64_offset: 0,
            str_cmp_offset: 0,
            str_find_offset: 0,
            str_starts_offset: 0,
            str_ends_offset: 0,
            str_upper_offset: 0,
            str_lower_offset: 0,
            str_trim_offset: 0,
            str_repeat_offset: 0,
            str_char_offset: 0,
            str_code_offset: 0,
            str_from_code_offset: 0,
            panic_oob_offset: 0,
            panic_div0_offset: 0,
            panic_alloc_offset: 0,
            panic_requires_offset: 0,
            panic_stack_offset: 0,
            str_pool: Vec::new(),
            str_map: HashMap::new(),
            current_fn_name: String::new(),
            current_fn_ret: Type::I64,
            current_fn_params: Vec::new(),
            current_fn_body_off: 0,
            inline_depth: 0,
            locals: HashMap::new(),
            var_regs: HashMap::new(),
            var_xmm: HashMap::new(),
            saved_xmms: Vec::new(),
            hot_vars: Vec::new(),
            saved_regs: Vec::new(),
            next_local_offset: 8,
            epilogue_patches: Vec::new(),
            loops: Vec::new(),
            max_frame_size: 32,
            max_outgoing_args: 4,
            frame_size_patch: 0,
            table_base_slots: HashMap::new(),
            vec_len_slots: HashMap::new(),
            vec_len_regs: HashMap::new(),
            owned_allocs: Vec::new(),
            narrow_u8_vecs: std::collections::HashSet::new(),
            checked_indices: std::collections::HashSet::new(),
            checked_expr_indices: std::collections::HashSet::new(),
            const_ints: HashMap::new(),
            global_consts: HashMap::new(),
            uses_gui: false,
            used_imports: vec![false; TOTAL_IMPORTS + externs.len()],
            linux,
            externs,
            debug: false,
            debug_file: String::new(),
            line_entries: Vec::new(),
            fn_ranges: Vec::new(),
        }
    }

    /// Appel d'une fonction declaree `extern "C"` (slot logique TOTAL_IMPORTS + idx).
    /// Meme convention d'appel que `win(...)` cote Kora (Win64 : rcx/rdx/r8/r9 puis pile ;
    /// cote ELF, le trampoline du module `elf_linux` traduit vers l'ABI SysV).
    fn compile_extern_call(&mut self, idx: usize, args: &[Expr]) -> Result<(), String> {
        let slot = TOTAL_IMPORTS + idx;
        let ret_bool = self.externs[idx].ret_bool;
        let ret_unit = self.externs[idx].ret_unit;
        if args.len() > 4 {
            self.max_outgoing_args = self.max_outgoing_args.max(args.len());
        }
        let mut arg_slots = Vec::with_capacity(args.len());
        for a in args {
            self.compile_expr(a)?;
            let s = self.alloc_anon_slot();
            self.emit_store_slot(s);
            arg_slots.push(s);
        }
        for (i, s) in arg_slots.into_iter().enumerate() {
            match i {
                0 => {
                    self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+s]
                    self.emit_i32(s);
                }
                1 => {
                    self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+s]
                    self.emit_i32(s);
                }
                2 => {
                    self.emit(&[0x4C, 0x8B, 0x85]); // mov r8, [rbp+s]
                    self.emit_i32(s);
                }
                3 => {
                    self.emit(&[0x4C, 0x8B, 0x8D]); // mov r9, [rbp+s]
                    self.emit_i32(s);
                }
                _ => {
                    let rsp_off = 32i32 + ((i - 4) as i32) * 8;
                    self.emit(&[0x48, 0x8B, 0x85]); // mov rax, [rbp+s]
                    self.emit_i32(s);
                    self.emit(&[0x48, 0x89, 0x84, 0x24]); // mov [rsp+rsp_off], rax
                    self.emit_i32(rsp_off);
                }
            }
        }
        self.emit_call_iat(slot);
        if ret_bool {
            // Normalise le retour C (int non nul) en booleen Kora 0/1.
            self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
            self.emit(&[0x0F, 0x95, 0xC0]); // setne al
            self.emit(&[0x0F, 0xB6, 0xC0]); // movzx eax, al
        } else if ret_unit {
            self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
        }
        Ok(())
    }

    fn emit(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    fn emit_u8(&mut self, b: u8) {
        self.code.push(b);
    }

    fn emit_i32(&mut self, v: i32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_i64(&mut self, v: i64) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn intern_str(&mut self, s: &str) -> (usize, usize) {
        if let Some(lit) = self.str_map.get(s) {
            return (lit.offset_in_pool, lit.len);
        }
        let offset = self.str_pool.len();
        self.str_pool.extend_from_slice(s.as_bytes());
        self.str_pool.push(0); // NUL-terminate for Win32 APIs and dynamic str runtime
        let len = s.len();
        self.str_map.insert(
            s.to_string(),
            StrLit {
                offset_in_pool: offset,
                len,
            },
        );
        (offset, len)
    }

    fn emit_call_iat(&mut self, slot: usize) {
        if slot < self.used_imports.len() {
            self.used_imports[slot] = true;
        }
        // call qword ptr [rip + disp32]  -> FF 15 disp32
        self.emit(&[0xFF, 0x15]);
        let patch_offset = self.code.len();
        self.emit_i32(0);
        self.relocs.push(PendingReloc {
            patch_offset,
            next_insn_offset: self.code.len(),
            target: RelocTarget::IatSlot(slot),
        });
    }

    fn emit_lea_str(&mut self, s: &str) {
        // lea rcx, [rip + disp32] -> 48 8D 0D disp32
        let (off, _) = self.intern_str(s);
        self.emit(&[0x48, 0x8D, 0x0D]);
        let patch_offset = self.code.len();
        self.emit_i32(0);
        self.relocs.push(PendingReloc {
            patch_offset,
            next_insn_offset: self.code.len(),
            target: RelocTarget::StrData(off),
        });
    }

    fn emit_lea_reg_str(&mut self, reg: u8, s: &str) {
        // lea reg, [rip + disp32]
        let (off, _) = self.intern_str(s);
        self.emit(&[rex(1, reg >> 3, 0, 0), 0x8D, 0x05 | ((reg & 7) << 3)]);
        let patch_offset = self.code.len();
        self.emit_i32(0);
        self.relocs.push(PendingReloc {
            patch_offset,
            next_insn_offset: self.code.len(),
            target: RelocTarget::StrData(off),
        });
    }

    fn emit_call_rel(&mut self, target: RelocTarget) {
        self.emit_u8(0xE8);
        let patch_offset = self.code.len();
        self.emit_i32(0);
        self.relocs.push(PendingReloc {
            patch_offset,
            next_insn_offset: self.code.len(),
            target,
        });
    }

    fn emit_jmp_placeholder(&mut self) -> usize {
        self.emit_u8(0xE9);
        let patch = self.code.len();
        self.emit_i32(0);
        patch
    }

    fn emit_jz_placeholder(&mut self) -> usize {
        self.emit(&[0x0F, 0x84]);
        let patch = self.code.len();
        self.emit_i32(0);
        patch
    }

    fn emit_jcc_placeholder(&mut self, cc: u8) -> usize {
        self.emit(&[0x0F, cc]);
        let patch = self.code.len();
        self.emit_i32(0);
        patch
    }

    fn patch_rel32(&mut self, patch_offset: usize, target_offset: usize) {
        let next = (patch_offset + 4) as i64;
        let disp = (target_offset as i64 - next) as i32;
        self.code[patch_offset..patch_offset + 4].copy_from_slice(&disp.to_le_bytes());
    }

    fn emit_bss_reloc(&mut self, bss_off: usize) {
        let patch_offset = self.code.len();
        self.emit_i32(0);
        self.relocs.push(PendingReloc {
            patch_offset,
            next_insn_offset: self.code.len(),
            target: RelocTarget::BssOff(bss_off),
        });
    }

    fn emit_entry_stub(&mut self) {
        if self.linux {
            self.emit_entry_stub_linux();
            return;
        }
        // Win64 entry point starts with rsp % 16 == 8.
        // sub rsp, 40 aligns rsp to 16 and reserves 32-byte shadow space.
        self.emit(&[0x48, 0x83, 0xEC, 0x28]);
        // Console en UTF-8 (CP 65001) : les chaînes Kora sont en UTF-8, sans cela les
        // caractères non-ASCII dépendent de la page de codes console (mojibake).
        self.emit(&[0xB9, 0x09, 0xFE, 0x00, 0x00]); // mov ecx, 65001
        self.emit_call_iat(IMP_SET_CONSOLE_OUTPUT_CP);
        // Tick de départ pour `clock_ms` (stocké dans le .bss).
        self.emit_call_iat(IMP_GET_TICK_COUNT64);
        self.emit(&[0x48, 0x89, 0x05]); // mov [rip+BSS_START_TICK_OFF], rax
        self.emit_bss_reloc(BSS_START_TICK_OFF);
        self.emit_call_rel(RelocTarget::Fn("main".to_string()));
        // Flush buffered stdout before exiting
        self.emit_call_rel(RelocTarget::FlushStdoutHelper);
        // xor ecx, ecx ; call [ExitProcess]
        self.emit(&[0x31, 0xC9]);
        self.emit_call_iat(IMP_EXIT_PROCESS);
        self.emit_u8(0xCC);
    }

    /// Point d'entrée ELF (`_start`) : le noyau Linux fournit argc/argv/envp sur
    /// la pile (rsp % 16 == 0). On sauvegarde argc, argv et envp dans le .bss,
    /// puis on appelle `main` avec l'alignement attendu par le codegen
    /// (rsp % 16 == 8 à l'entrée de `main`). Sortie par exit_group(0).
    fn emit_entry_stub_linux(&mut self) {
        use crate::elf_linux::*;
        // mov rax, [rsp] ; mov [rip+ARGC], rax
        self.emit(&[0x48, 0x8B, 0x04, 0x24]);
        self.emit(&[0x48, 0x89, 0x05]);
        self.emit_bss_reloc(LINUX_ARGC_OFF);
        // lea rax, [rsp+8] ; mov [rip+ARGV], rax
        self.emit(&[0x48, 0x8D, 0x44, 0x24, 0x08]);
        self.emit(&[0x48, 0x89, 0x05]);
        self.emit_bss_reloc(LINUX_ARGV_OFF);
        // envp = argv + (argc+1)*8 = rsp + (argc+2)*8
        // mov rcx, [rsp] ; add rcx, 2 ; lea rax, [rsp+rcx*8] ; mov [rip+ENVP], rax
        self.emit(&[0x48, 0x8B, 0x0C, 0x24]);
        self.emit(&[0x48, 0x83, 0xC1, 0x02]);
        self.emit(&[0x48, 0x8D, 0x04, 0xCC]);
        self.emit(&[0x48, 0x89, 0x05]);
        self.emit_bss_reloc(LINUX_ENVP_OFF);
        // Tick de départ pour `clock_ms` (stocké dans le .bss).
        self.emit_call_iat(IMP_GET_TICK_COUNT64);
        self.emit(&[0x48, 0x89, 0x05]); // mov [rip+BSS_START_TICK_OFF], rax
        self.emit_bss_reloc(BSS_START_TICK_OFF);
        // sub rsp, 32 ; call main ; call flush_stdout
        self.emit(&[0x48, 0x83, 0xEC, 0x20]);
        self.emit_call_rel(RelocTarget::Fn("main".to_string()));
        self.emit_call_rel(RelocTarget::FlushStdoutHelper);
        // xor edi, edi ; mov eax, 231 ; syscall ; hlt
        self.emit(&[0x31, 0xFF, 0xB8, 0xE7, 0x00, 0x00, 0x00, 0x0F, 0x05, 0xF4]);
    }

    fn emit_flush_stdout_helper(&mut self) {
        // __kora_flush_stdout()
        self.flush_stdout_offset = self.code.len();
        // push rbp; mov rbp, rsp; sub rsp, 48
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x30]);
        // mov rax, [rip + BSS_LEN_OFF]
        self.emit(&[0x48, 0x8B, 0x05]);
        self.emit_bss_reloc(BSS_LEN_OFF);
        // test rax, rax; jz .done
        self.emit(&[0x48, 0x85, 0xC0]);
        let jz_done = self.emit_jz_placeholder();
        // mov rcx, [rip + BSS_HANDLE_OFF]
        self.emit(&[0x48, 0x8B, 0x0D]);
        self.emit_bss_reloc(BSS_HANDLE_OFF);
        // test rcx, rcx; jnz .have_handle
        self.emit(&[0x48, 0x85, 0xC9]);
        let jnz_have = self.emit_jcc_placeholder(0x85);
        // mov ecx, -11 (STD_OUTPUT_HANDLE); call GetStdHandle
        self.emit(&[0xB9, 0xF5, 0xFF, 0xFF, 0xFF]);
        self.emit_call_iat(IMP_GET_STD_HANDLE);
        // mov [rip + BSS_HANDLE_OFF], rax
        self.emit(&[0x48, 0x89, 0x05]);
        self.emit_bss_reloc(BSS_HANDLE_OFF);
        // mov rcx, rax
        self.emit(&[0x48, 0x89, 0xC1]);
        let have_handle = self.code.len();
        self.patch_rel32(jnz_have, have_handle);
        // lea rdx, [rip + BSS_BUF_OFF]
        self.emit(&[0x48, 0x8D, 0x15]);
        self.emit_bss_reloc(BSS_BUF_OFF);
        // mov r8, [rip + BSS_LEN_OFF]
        self.emit(&[0x4C, 0x8B, 0x05]);
        self.emit_bss_reloc(BSS_LEN_OFF);
        // lea r9, [rbp - 8]
        self.emit(&[0x4C, 0x8D, 0x4D, 0xF8]);
        // mov qword [rsp + 32], 0
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x00, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_WRITE_FILE);
        // mov qword [rip + BSS_LEN_OFF], 0
        // (note: RIP-relative imm32 is 7 bytes; use xor eax,eax; mov [rip+len], rax)
        self.emit(&[0x31, 0xC0, 0x48, 0x89, 0x05]);
        self.emit_bss_reloc(BSS_LEN_OFF);
        let done = self.code.len();
        self.patch_rel32(jz_done, done);
        // add rsp, 48; pop rbp; ret
        self.emit(&[0x48, 0x83, 0xC4, 0x30, 0x5D, 0xC3]);
    }

    fn emit_print_str_helper(&mut self) {
        // __kora_print_str(rcx = ptr, rdx = len) — buffered 16 KB stdout writer
        self.print_str_offset = self.code.len();
        // test rdx, rdx; jz .ret_fast
        self.emit(&[0x48, 0x85, 0xD2]);
        let jz_fast = self.emit_jz_placeholder();
        // push rbp; mov rbp, rsp; push rsi; push rdi; sub rsp, 64
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x56, 0x57, 0x48, 0x83, 0xEC, 0x40]);
        // Save ptr in [rbp-24], len in [rbp-32]
        self.emit(&[0x48, 0x89, 0x4D, 0xE8]);
        self.emit(&[0x48, 0x89, 0x55, 0xE0]);
        // cmp rdx, STDOUT_BUF_SIZE; jae .large
        self.emit(&[0x48, 0x81, 0xFA]);
        self.emit_i32(STDOUT_BUF_SIZE as i32);
        let jae_large = self.emit_jcc_placeholder(0x83);
        // mov r8, [rip + BSS_LEN_OFF]
        self.emit(&[0x4C, 0x8B, 0x05]);
        self.emit_bss_reloc(BSS_LEN_OFF);
        // lea r9, [r8 + rdx]
        self.emit(&[0x4D, 0x8D, 0x0C, 0x10]);
        // cmp r9, STDOUT_BUF_SIZE; jbe .append
        self.emit(&[0x49, 0x81, 0xF9]);
        self.emit_i32(STDOUT_BUF_SIZE as i32);
        let jbe_append = self.emit_jcc_placeholder(0x86);
        // Buffer full -> flush first
        self.emit_call_rel(RelocTarget::FlushStdoutHelper);
        // xor r8d, r8d
        self.emit(&[0x45, 0x31, 0xC0]);
        let append_off = self.code.len();
        self.patch_rel32(jbe_append, append_off);
        // lea rdi, [rip + BSS_BUF_OFF]; add rdi, r8
        self.emit(&[0x48, 0x8D, 0x3D]);
        self.emit_bss_reloc(BSS_BUF_OFF);
        self.emit(&[0x4C, 0x01, 0xC7]);
        // mov rsi, [rbp-24]; mov rcx, [rbp-32]; cld; rep movsb
        self.emit(&[0x48, 0x8B, 0x75, 0xE8]);
        self.emit(&[0x48, 0x8B, 0x4D, 0xE0]);
        self.emit(&[0xFC, 0xF3, 0xA4]);
        // Update BSS_LEN_OFF: mov rax, [rip+len]; add rax, [rbp-32]; mov [rip+len], rax
        self.emit(&[0x48, 0x8B, 0x05]);
        self.emit_bss_reloc(BSS_LEN_OFF);
        self.emit(&[0x48, 0x03, 0x45, 0xE0]);
        self.emit(&[0x48, 0x89, 0x05]);
        self.emit_bss_reloc(BSS_LEN_OFF);
        let jmp_done = self.emit_jmp_placeholder();
        // .large:
        let large_off = self.code.len();
        self.patch_rel32(jae_large, large_off);
        self.emit_call_rel(RelocTarget::FlushStdoutHelper);
        // mov rcx, [rip + BSS_HANDLE_OFF]; test rcx, rcx; jnz .lh
        self.emit(&[0x48, 0x8B, 0x0D]);
        self.emit_bss_reloc(BSS_HANDLE_OFF);
        self.emit(&[0x48, 0x85, 0xC9]);
        let jnz_lh = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xB9, 0xF5, 0xFF, 0xFF, 0xFF]);
        self.emit_call_iat(IMP_GET_STD_HANDLE);
        self.emit(&[0x48, 0x89, 0x05]);
        self.emit_bss_reloc(BSS_HANDLE_OFF);
        self.emit(&[0x48, 0x89, 0xC1]);
        let lh_off = self.code.len();
        self.patch_rel32(jnz_lh, lh_off);
        self.emit(&[0x48, 0x8B, 0x55, 0xE8]); // mov rdx, [rbp-24]
        self.emit(&[0x4C, 0x8B, 0x45, 0xE0]); // mov r8, [rbp-32]
        self.emit(&[0x4C, 0x8D, 0x4D, 0xD8]); // lea r9, [rbp-40]
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x00, 0x00, 0x00, 0x00]); // [rsp+32] = 0
        self.emit_call_iat(IMP_WRITE_FILE);
        // .done:
        let done_off = self.code.len();
        self.patch_rel32(jmp_done, done_off);
        // add rsp, 64; pop rdi; pop rsi; pop rbp
        self.emit(&[0x48, 0x83, 0xC4, 0x40, 0x5F, 0x5E, 0x5D]);
        let ret_fast = self.code.len();
        self.patch_rel32(jz_fast, ret_fast);
        self.emit_u8(0xC3);
    }

    fn emit_panic_stub(&mut self, msg: &str) -> usize {
        let off = self.code.len();
        // Ensure Win64 alignment before calling print_str + flush + ExitProcess(101)
        self.emit(&[0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
        self.emit(&[0x48, 0x83, 0xEC, 0x20]); // sub rsp, 32
        let (_, len) = self.intern_str(msg);
        self.emit_lea_str(msg);
        self.emit(&[0x48, 0xC7, 0xC2]);       // mov rdx, len
        self.emit_i32(len as i32);
        self.emit_call_rel(RelocTarget::PrintStrHelper);
        self.emit_call_rel(RelocTarget::FlushStdoutHelper);
        self.emit(&[0xB9, 0x65, 0x00, 0x00, 0x00]); // mov ecx, 101
        self.emit_call_iat(IMP_EXIT_PROCESS);
        self.emit_u8(0xCC);
        off
    }

    fn emit_universal_str_file_helpers(&mut self) {
        // 1. __kora_str_len(rcx = cstr) -> rax (0 if NULL)
        self.str_len_offset = self.code.len();
        self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
        self.emit(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        let jz_len_done = self.emit_jz_placeholder();
        let len_loop = self.code.len();
        self.emit(&[0x80, 0x3C, 0x01, 0x00]); // cmp byte [rcx + rax], 0
        let jz_len_end = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xFF, 0xC0]); // inc rax
        let back_len = self.emit_jmp_placeholder();
        self.patch_rel32(back_len, len_loop);
        let len_done = self.code.len();
        self.patch_rel32(jz_len_done, len_done);
        self.patch_rel32(jz_len_end, len_done);
        self.emit_u8(0xC3); // ret

        // 2. __kora_str_eq(rcx = a, rdx = b) -> rax (0/1)
        self.str_eq_offset = self.code.len();
        self.emit(&[0x48, 0x39, 0xD1]); // cmp rcx, rdx
        let je_eq_same = self.emit_jz_placeholder();
        self.emit(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        let jz_eq_false1 = self.emit_jz_placeholder();
        self.emit(&[0x48, 0x85, 0xD2]); // test rdx, rdx
        let jz_eq_false2 = self.emit_jz_placeholder();
        let eq_loop = self.code.len();
        self.emit(&[0x44, 0x0F, 0xB6, 0x01]); // movzx r8d, byte [rcx]
        self.emit(&[0x44, 0x0F, 0xB6, 0x0A]); // movzx r9d, byte [rdx]
        self.emit(&[0x45, 0x38, 0xC8]); // cmp r8b, r9b
        let jne_eq_false = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x45, 0x84, 0xC0]); // test r8b, r8b
        let jz_eq_true = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xFF, 0xC1]); // inc rcx
        self.emit(&[0x48, 0xFF, 0xC2]); // inc rdx
        let back_eq = self.emit_jmp_placeholder();
        self.patch_rel32(back_eq, eq_loop);
        let eq_true = self.code.len();
        self.patch_rel32(je_eq_same, eq_true);
        self.patch_rel32(jz_eq_true, eq_true);
        self.emit(&[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]); // mov eax, 1; ret
        let eq_false = self.code.len();
        self.patch_rel32(jz_eq_false1, eq_false);
        self.patch_rel32(jz_eq_false2, eq_false);
        self.patch_rel32(jne_eq_false, eq_false);
        self.emit(&[0x31, 0xC0, 0xC3]); // xor eax, eax; ret

        // 3. __kora_print_cstr(rcx = cstr) -> prints cstr + '\n' via buffered stdout
        self.print_cstr_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x30]); // sub rsp, 48
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // [rbp-8] = cstr
        self.emit_call_rel(RelocTarget::StrLenHelper); // rax = len
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]); // rcx = cstr
        self.emit(&[0x48, 0x89, 0xC2]);       // rdx = len
        self.emit_call_rel(RelocTarget::PrintStrHelper);
        let (_, _) = self.intern_str("\n");
        self.emit_lea_str("\n");
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]); // mov edx, 1
        self.emit_call_rel(RelocTarget::PrintStrHelper);
        self.emit(&[0x48, 0x83, 0xC4, 0x30, 0x5D, 0xC3]);

        // 4. __kora_str_concat(rcx = a, rdx = b) -> rax (VirtualAlloc'd NUL-terminated string)
        self.str_concat_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x50]); // sub rsp, 80
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // [rbp-8] = a
        self.emit(&[0x48, 0x89, 0x55, 0xF0]); // [rbp-16] = b
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit(&[0x48, 0x89, 0x45, 0xE8]); // [rbp-24] = la
        self.emit(&[0x48, 0x8B, 0x4D, 0xF0]); // rcx = b
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit(&[0x48, 0x89, 0x45, 0xE0]); // [rbp-32] = lb
        // size = la + lb + 1
        self.emit(&[0x48, 0x8B, 0x55, 0xE8]); // rdx = la
        self.emit(&[0x48, 0x01, 0xC2]);       // rdx += lb
        self.emit(&[0x48, 0xFF, 0xC2]);       // rdx += 1
        self.emit(&[0x31, 0xC9]);             // rcx = 0
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]); // MEM_COMMIT|MEM_RESERVE
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]); // PAGE_READWRITE
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit(&[0x48, 0x89, 0x45, 0xD8]); // [rbp-40] = out
        // copy a
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]); // rcx = a
        self.emit(&[0x4C, 0x8B, 0x55, 0xE8]); // r10 = la
        self.emit(&[0x48, 0x89, 0xC2]);       // rdx = out
        self.emit(&[0x45, 0x31, 0xC9]);       // r9 = 0
        let cp_a = self.code.len();
        self.emit(&[0x4D, 0x39, 0xD1]);       // cmp r9, r10
        let jge_a = self.emit_jcc_placeholder(0x8D);
        self.emit(&[0x46, 0x0F, 0xB6, 0x04, 0x09]); // movzx r8d, byte [rcx+r9]
        self.emit(&[0x46, 0x88, 0x04, 0x0A]);       // mov byte [rdx+r9], r8b
        self.emit(&[0x49, 0xFF, 0xC1]);             // inc r9
        let bk_a = self.emit_jmp_placeholder();
        self.patch_rel32(bk_a, cp_a);
        let done_a = self.code.len();
        self.patch_rel32(jge_a, done_a);
        // copy b to out + la
        self.emit(&[0x4C, 0x01, 0xD2]);       // rdx = out + la
        self.emit(&[0x48, 0x8B, 0x4D, 0xF0]); // rcx = b
        self.emit(&[0x4C, 0x8B, 0x55, 0xE0]); // r10 = lb
        self.emit(&[0x45, 0x31, 0xC9]);       // r9 = 0
        let cp_b = self.code.len();
        self.emit(&[0x4D, 0x39, 0xD1]);       // cmp r9, r10
        let jge_b = self.emit_jcc_placeholder(0x8D);
        self.emit(&[0x46, 0x0F, 0xB6, 0x04, 0x09]); // movzx r8d, byte [rcx+r9]
        self.emit(&[0x46, 0x88, 0x04, 0x0A]);       // mov byte [rdx+r9], r8b
        self.emit(&[0x49, 0xFF, 0xC1]);             // inc r9
        let bk_b = self.emit_jmp_placeholder();
        self.patch_rel32(bk_b, cp_b);
        let done_b = self.code.len();
        self.patch_rel32(jge_b, done_b);
        self.emit(&[0x42, 0xC6, 0x04, 0x0A, 0x00]); // mov byte [rdx+r9], 0
        self.emit(&[0x48, 0x8B, 0x45, 0xD8]);       // mov rax, out
        self.emit(&[0x48, 0x83, 0xC4, 0x50, 0x5D, 0xC3]);

        // 5. __kora_str_contains(rcx = hay, rdx = needle) -> rax (0/1)
        self.str_contains_offset = self.code.len();
        self.emit(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        let jz_ct_no1 = self.emit_jz_placeholder();
        self.emit(&[0x48, 0x85, 0xD2]); // test rdx, rdx
        let jz_ct_no2 = self.emit_jz_placeholder();
        // empty needle => 1
        self.emit(&[0x80, 0x3A, 0x00]); // cmp byte [rdx], 0
        let jz_ct_yes1 = self.emit_jz_placeholder();
        let ct_outer = self.code.len();
        self.emit(&[0x80, 0x39, 0x00]); // cmp byte [rcx], 0
        let jz_ct_no3 = self.emit_jz_placeholder();
        self.emit(&[0x45, 0x31, 0xD2]); // r10 = 0
        let ct_inner = self.code.len();
        self.emit(&[0x46, 0x0F, 0xB6, 0x0C, 0x12]); // movzx r9d, byte [rdx+r10]
        self.emit(&[0x45, 0x84, 0xC9]); // test r9b, r9b
        let jz_ct_yes2 = self.emit_jz_placeholder();
        self.emit(&[0x46, 0x0F, 0xB6, 0x04, 0x11]); // movzx r8d, byte [rcx+r10]
        self.emit(&[0x45, 0x38, 0xC8]); // cmp r8b, r9b
        let jne_ct_next = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x49, 0xFF, 0xC2]); // inc r10
        let bk_ct_in = self.emit_jmp_placeholder();
        self.patch_rel32(bk_ct_in, ct_inner);
        let ct_next = self.code.len();
        self.patch_rel32(jne_ct_next, ct_next);
        self.emit(&[0x48, 0xFF, 0xC1]); // inc rcx
        let bk_ct_out = self.emit_jmp_placeholder();
        self.patch_rel32(bk_ct_out, ct_outer);
        let ct_yes = self.code.len();
        self.patch_rel32(jz_ct_yes1, ct_yes);
        self.patch_rel32(jz_ct_yes2, ct_yes);
        self.emit(&[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]);
        let ct_no = self.code.len();
        self.patch_rel32(jz_ct_no1, ct_no);
        self.patch_rel32(jz_ct_no2, ct_no);
        self.patch_rel32(jz_ct_no3, ct_no);
        self.emit(&[0x31, 0xC0, 0xC3]);

        // 6. __kora_str_slice(rcx = s, rdx = start, r8 = end) -> rax
        self.str_slice_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x50]);
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // [rbp-8] = s
        self.emit(&[0x48, 0x89, 0x55, 0xF0]); // [rbp-16] = start
        self.emit(&[0x4C, 0x89, 0x45, 0xE8]); // [rbp-24] = end
        self.emit_call_rel(RelocTarget::StrLenHelper); // rax = len
        // clamp start to [0, len]
        self.emit(&[0x48, 0x8B, 0x4D, 0xF0]); // rcx = start
        self.emit(&[0x48, 0x85, 0xC9]);
        let jge_s0 = self.emit_jcc_placeholder(0x8D);
        self.emit(&[0x48, 0x31, 0xC9]); // start = 0
        let s0_ok = self.code.len();
        self.patch_rel32(jge_s0, s0_ok);
        self.emit(&[0x48, 0x39, 0xC1]); // cmp rcx, rax
        let jle_sl = self.emit_jcc_placeholder(0x8E);
        self.emit(&[0x48, 0x89, 0xC1]); // start = len
        let sl_ok = self.code.len();
        self.patch_rel32(jle_sl, sl_ok);
        // clamp end to [start, len]
        self.emit(&[0x48, 0x8B, 0x55, 0xE8]); // rdx = end
        self.emit(&[0x48, 0x39, 0xC2]); // cmp rdx, rax
        let jle_el = self.emit_jcc_placeholder(0x8E);
        self.emit(&[0x48, 0x89, 0xC2]); // end = len
        let el_ok = self.code.len();
        self.patch_rel32(jle_el, el_ok);
        self.emit(&[0x48, 0x39, 0xCA]); // cmp rdx, rcx
        let jge_es = self.emit_jcc_placeholder(0x8D);
        self.emit(&[0x48, 0x89, 0xCA]); // end = start
        let es_ok = self.code.len();
        self.patch_rel32(jge_es, es_ok);
        self.emit(&[0x48, 0x89, 0x4D, 0xF0]); // save clamped start
        self.emit(&[0x48, 0x29, 0xCA]);       // rdx = slice_len = end - start
        self.emit(&[0x48, 0x89, 0x55, 0xE0]); // [rbp-32] = slice_len
        self.emit(&[0x48, 0xFF, 0xC2]);       // size = slice_len + 1
        self.emit(&[0x31, 0xC9]);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]); // rcx = s
        self.emit(&[0x48, 0x03, 0x4D, 0xF0]); // rcx += start
        self.emit(&[0x4C, 0x8B, 0x55, 0xE0]); // r10 = slice_len
        self.emit(&[0x45, 0x31, 0xC9]);       // r9 = 0
        let sl_cp = self.code.len();
        self.emit(&[0x4D, 0x39, 0xD1]);
        let jge_sl_cp = self.emit_jcc_placeholder(0x8D);
        self.emit(&[0x46, 0x0F, 0xB6, 0x04, 0x09]); // r8b = [rcx+r9]
        self.emit(&[0x46, 0x88, 0x04, 0x08]);       // [rax+r9] = r8b
        self.emit(&[0x49, 0xFF, 0xC1]);
        let bk_sl_cp = self.emit_jmp_placeholder();
        self.patch_rel32(bk_sl_cp, sl_cp);
        let done_sl_cp = self.code.len();
        self.patch_rel32(jge_sl_cp, done_sl_cp);
        self.emit(&[0x42, 0xC6, 0x04, 0x08, 0x00]); // NUL terminate
        self.emit(&[0x48, 0x83, 0xC4, 0x50, 0x5D, 0xC3]);

        // 7. __kora_str_to_int(rcx = s) -> rax
        self.str_to_int_offset = self.code.len();
        self.emit(&[0x48, 0x31, 0xC0]); // acc = 0
        self.emit(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        let jz_sti_ret = self.emit_jz_placeholder();
        // skip spaces/tabs/newlines
        let sti_ws = self.code.len();
        self.emit(&[0x44, 0x0F, 0xB6, 0x09]); // r9d = [rcx]
        self.emit(&[0x41, 0x80, 0xF9, b' ']);
        let je_ws1 = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, b'\t']);
        let je_ws2 = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, b'\r']);
        let je_ws3 = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, b'\n']);
        let jne_ws = self.emit_jcc_placeholder(0x85);
        let adv_ws = self.code.len();
        for p in [je_ws1, je_ws2, je_ws3] { self.patch_rel32(p, adv_ws); }
        self.emit(&[0x48, 0xFF, 0xC1]);
        let bk_ws = self.emit_jmp_placeholder();
        self.patch_rel32(bk_ws, sti_ws);
        let after_ws = self.code.len();
        self.patch_rel32(jne_ws, after_ws);
        self.emit(&[0x31, 0xD2]); // neg = 0
        self.emit(&[0x41, 0x80, 0xF9, b'-']);
        let jne_neg = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]); // neg = 1
        self.emit(&[0x48, 0xFF, 0xC1]);
        let sti_loop = self.code.len();
        self.patch_rel32(jne_neg, sti_loop);
        self.emit(&[0x44, 0x0F, 0xB6, 0x09]);
        self.emit(&[0x41, 0x80, 0xF9, b'0']);
        let jb_sti = self.emit_jcc_placeholder(0x82);
        self.emit(&[0x41, 0x80, 0xF9, b'9']);
        let ja_sti = self.emit_jcc_placeholder(0x87);
        self.emit(&[0x41, 0x83, 0xE9, b'0']);
        self.emit(&[0x48, 0x6B, 0xC0, 0x0A]); // imul rax, rax, 10
        self.emit(&[0x4C, 0x01, 0xC8]);       // add rax, r9
        self.emit(&[0x48, 0xFF, 0xC1]);
        let bk_sti = self.emit_jmp_placeholder();
        self.patch_rel32(bk_sti, sti_loop);
        let sti_end = self.code.len();
        self.patch_rel32(jb_sti, sti_end);
        self.patch_rel32(ja_sti, sti_end);
        self.emit(&[0x85, 0xD2]);
        let jz_sti_pos = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xF7, 0xD8]); // neg rax
        let sti_ret = self.code.len();
        self.patch_rel32(jz_sti_ret, sti_ret);
        self.patch_rel32(jz_sti_pos, sti_ret);
        self.emit_u8(0xC3);

        // 8. __kora_int_to_str(rcx = n) -> rax (VirtualAlloc'd 32-byte NUL-terminated string)
        self.int_to_str_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x50]);
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // [rbp-8] = n
        self.emit(&[0x31, 0xC9]);
        self.emit(&[0xBA, 0x20, 0x00, 0x00, 0x00]); // 32 bytes
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit(&[0x48, 0x89, 0x45, 0xF0]); // [rbp-16] = out
        // Format backwards at [rbp-24]..[rbp-48]
        self.emit(&[0x48, 0x8D, 0x4D, 0xE8]); // lea rcx, [rbp-24]
        self.emit(&[0xC6, 0x01, 0x00]);       // NUL
        self.emit(&[0x48, 0x8B, 0x45, 0xF8]); // rax = n
        self.emit(&[0x45, 0x31, 0xDB]);       // r11 = neg flag
        self.emit(&[0x48, 0x85, 0xC0]);
        let jge_its = self.emit_jcc_placeholder(0x8D);
        self.emit(&[0x41, 0xBB, 0x01, 0x00, 0x00, 0x00]);
        self.emit(&[0x48, 0xF7, 0xD8]); // neg rax
        let its_loop = self.code.len();
        self.patch_rel32(jge_its, its_loop);
        self.emit(&[0x41, 0xBA, 0x0A, 0x00, 0x00, 0x00]); // r10 = 10
        let its_dig = self.code.len();
        self.emit(&[0x48, 0xFF, 0xC9]);       // dec rcx
        self.emit(&[0x48, 0x31, 0xD2]);       // xor rdx, rdx
        self.emit(&[0x49, 0xF7, 0xF2]);       // div r10
        self.emit(&[0x80, 0xC2, b'0']);
        self.emit(&[0x88, 0x11]);             // mov [rcx], dl
        self.emit(&[0x48, 0x85, 0xC0]);
        let jnz_its = self.emit_jcc_placeholder(0x85);
        self.patch_rel32(jnz_its, its_dig);
        self.emit(&[0x45, 0x85, 0xDB]);
        let jz_its_pos = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xFF, 0xC9]);
        self.emit(&[0xC6, 0x01, b'-']);
        let its_cp_start = self.code.len();
        self.patch_rel32(jz_its_pos, its_cp_start);
        // Copy from rcx to out
        self.emit(&[0x48, 0x8B, 0x45, 0xF0]); // rax = out
        self.emit(&[0x45, 0x31, 0xC9]);       // r9 = 0
        let its_cp = self.code.len();
        self.emit(&[0x44, 0x0F, 0xB6, 0x01]); // r8b = [rcx]
        self.emit(&[0x46, 0x88, 0x04, 0x08]); // [rax+r9] = r8b
        self.emit(&[0x45, 0x84, 0xC0]);
        let jz_its_done = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xFF, 0xC1]);
        self.emit(&[0x49, 0xFF, 0xC1]);
        let bk_its_cp = self.emit_jmp_placeholder();
        self.patch_rel32(bk_its_cp, its_cp);
        let its_done = self.code.len();
        self.patch_rel32(jz_its_done, its_done);
        self.emit(&[0x48, 0x83, 0xC4, 0x50, 0x5D, 0xC3]);

        // 9. __kora_file_exists(rcx = path) -> rax (0/1)
        self.file_exists_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x20]);
        self.emit_call_iat(IMP_GET_FILE_ATTRIBUTES_A);
        self.emit(&[0x83, 0xF8, 0xFF]); // cmp eax, -1
        self.emit(&[0x0F, 0x95, 0xC0]); // setne al
        self.emit(&[0x48, 0x0F, 0xB6, 0xC0]); // movzx rax, al
        self.emit(&[0x48, 0x83, 0xC4, 0x20, 0x5D, 0xC3]);

        // 10. __kora_read_file(rcx = path) -> rax (NUL-terminated content or "")
        self.read_file_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x50]); // sub rsp, 80 (16B aligned)
        // CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL)
        self.emit(&[0xBA, 0x00, 0x00, 0x00, 0x80]); // edx = 0x80000000
        self.emit(&[0x41, 0xB8, 0x01, 0x00, 0x00, 0x00]); // r8d = 1
        self.emit(&[0x45, 0x31, 0xC9]); // r9 = 0
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x03, 0x00, 0x00, 0x00]); // OPEN_EXISTING
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x28, 0x80, 0x00, 0x00, 0x00]); // FILE_ATTRIBUTE_NORMAL
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x30, 0x00, 0x00, 0x00, 0x00]); // NULL
        self.emit_call_iat(IMP_CREATE_FILE_A);
        self.emit(&[0x48, 0x83, 0xF8, 0xFF]); // cmp rax, -1 (INVALID_HANDLE_VALUE)
        let je_rf_fail1 = self.emit_jz_placeholder();
        self.emit(&[0x48, 0x89, 0x45, 0xF8]); // [rbp-8] = handle
        // GetFileSize(handle, NULL)
        self.emit(&[0x48, 0x89, 0xC1]);
        self.emit(&[0x31, 0xD2]);
        self.emit_call_iat(IMP_GET_FILE_SIZE);
        self.emit(&[0x83, 0xF8, 0xFF]); // cmp eax, -1
        let je_rf_close_fail = self.emit_jz_placeholder();
        self.emit(&[0x89, 0xC0]); // zero-extend eax -> rax
        self.emit(&[0x48, 0x89, 0x45, 0xF0]); // [rbp-16] = size
        // VirtualAlloc(0, size + 1, 0x3000, 4)
        self.emit(&[0x48, 0x8D, 0x50, 0x01]); // rdx = size + 1
        self.emit(&[0x31, 0xC9]);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit(&[0x48, 0x89, 0x45, 0xE8]); // [rbp-24] = buf
        // ReadFile(handle, buf, size, &[rbp-32], NULL)
        self.emit(&[0x48, 0xC7, 0x45, 0xE0, 0x00, 0x00, 0x00, 0x00]); // bytes_read = 0
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]); // rcx = handle
        self.emit(&[0x48, 0x8B, 0x55, 0xE8]); // rdx = buf
        self.emit(&[0x44, 0x8B, 0x45, 0xF0]); // r8d = size
        self.emit(&[0x4C, 0x8D, 0x4D, 0xE0]); // r9 = &[rbp-32]
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x00, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_READ_FILE);
        // CloseHandle(handle)
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]);
        self.emit_call_iat(IMP_CLOSE_HANDLE);
        // NUL-terminate buf[bytes_read]
        self.emit(&[0x48, 0x8B, 0x45, 0xE8]); // rax = buf
        self.emit(&[0x8B, 0x4D, 0xE0]);       // ecx = bytes_read
        self.emit(&[0xC6, 0x04, 0x08, 0x00]); // mov byte [rax+rcx], 0
        let jmp_rf_ret = self.emit_jmp_placeholder();
        let rf_close_fail = self.code.len();
        self.patch_rel32(je_rf_close_fail, rf_close_fail);
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]);
        self.emit_call_iat(IMP_CLOSE_HANDLE);
        let rf_fail = self.code.len();
        self.patch_rel32(je_rf_fail1, rf_fail);
        let (_, _) = self.intern_str("");
        self.emit_lea_str("");
        self.emit(&[0x48, 0x89, 0xC8]); // mov rax, rcx ("")
        let rf_ret = self.code.len();
        self.patch_rel32(jmp_rf_ret, rf_ret);
        self.emit(&[0x48, 0x83, 0xC4, 0x50, 0x5D, 0xC3]);

        // 11. __kora_write_file(rcx = path, rdx = content) -> rax (bytes written or -1)
        self.write_file_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x50]);
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // [rbp-8] = path
        self.emit(&[0x48, 0x89, 0x55, 0xF0]); // [rbp-16] = content
        // len = str_len(content)
        self.emit(&[0x48, 0x89, 0xD1]); // rcx = content
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit(&[0x48, 0x89, 0x45, 0xE8]); // [rbp-24] = len
        // CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL)
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]); // rcx = path
        self.emit(&[0xBA, 0x00, 0x00, 0x00, 0x40]); // edx = 0x40000000
        self.emit(&[0x45, 0x31, 0xC0]); // r8d = 0
        self.emit(&[0x45, 0x31, 0xC9]); // r9 = 0
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x02, 0x00, 0x00, 0x00]); // CREATE_ALWAYS
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x28, 0x80, 0x00, 0x00, 0x00]); // FILE_ATTRIBUTE_NORMAL
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x30, 0x00, 0x00, 0x00, 0x00]); // NULL
        self.emit_call_iat(IMP_CREATE_FILE_A);
        self.emit(&[0x48, 0x83, 0xF8, 0xFF]);
        let je_wf_fail = self.emit_jz_placeholder();
        self.emit(&[0x48, 0x89, 0x45, 0xE0]); // [rbp-32] = handle
        self.emit(&[0x48, 0xC7, 0x45, 0xD8, 0x00, 0x00, 0x00, 0x00]); // written = 0
        self.emit(&[0x48, 0x89, 0xC1]);       // rcx = handle
        self.emit(&[0x48, 0x8B, 0x55, 0xF0]); // rdx = content
        self.emit(&[0x44, 0x8B, 0x45, 0xE8]); // r8d = len
        self.emit(&[0x4C, 0x8D, 0x4D, 0xD8]); // r9 = &written
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x00, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_WRITE_FILE);
        self.emit(&[0x48, 0x8B, 0x4D, 0xE0]);
        self.emit_call_iat(IMP_CLOSE_HANDLE);
        self.emit(&[0x8B, 0x45, 0xD8]); // eax = written (zero-extended)
        let jmp_wf_ret = self.emit_jmp_placeholder();
        let wf_fail = self.code.len();
        self.patch_rel32(je_wf_fail, wf_fail);
        self.emit(&[0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov rax, -1
        let wf_ret = self.code.len();
        self.patch_rel32(jmp_wf_ret, wf_ret);
        self.emit(&[0x48, 0x83, 0xC4, 0x50, 0x5D, 0xC3]);

        // 12. __kora_arg_str(rcx = target_idx) -> rax (VirtualAlloc'd NUL-terminated argv[idx] or "")
        self.arg_str_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x40]);
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // [rbp-8] = target_idx
        self.emit_call_iat(IMP_GET_COMMAND_LINE_A);
        self.emit(&[0x49, 0xC7, 0xC2, 0xFF, 0xFF, 0xFF, 0xFF]); // r10 = cur_idx = -1
        self.emit(&[0x31, 0xD2]); // in_token = 0
        self.emit(&[0x45, 0x31, 0xC0]); // in_quote = 0
        self.emit(&[0x4C, 0x8B, 0x5D, 0xF8]); // r11 = target_idx
        let as_loop = self.code.len();
        self.emit(&[0x44, 0x0F, 0xB6, 0x08]); // r9d = [rax]
        self.emit(&[0x45, 0x85, 0xC9]);
        let jz_as_miss = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, b'"']);
        let jne_as_q = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x41, 0x83, 0xF0, 0x01]);
        self.emit(&[0x85, 0xD2]);
        let jnz_as_n1 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]);
        self.emit(&[0x49, 0xFF, 0xC2]);
        self.emit(&[0x4D, 0x39, 0xDA]);
        let je_as_fq = self.emit_jz_placeholder();
        let jmp_as_n1 = self.emit_jmp_placeholder();
        let as_not_q = self.code.len();
        self.patch_rel32(jne_as_q, as_not_q);
        self.emit(&[0x45, 0x85, 0xC0]);
        let jnz_as_n2 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x41, 0x80, 0xF9, b' ']);
        let je_as_ws1 = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, b'\t']);
        let je_as_ws2 = self.emit_jz_placeholder();
        self.emit(&[0x85, 0xD2]);
        let jnz_as_n3 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]);
        self.emit(&[0x49, 0xFF, 0xC2]);
        self.emit(&[0x4D, 0x39, 0xDA]);
        let je_as_fp = self.emit_jz_placeholder();
        let jmp_as_n2 = self.emit_jmp_placeholder();
        let as_ws = self.code.len();
        self.patch_rel32(je_as_ws1, as_ws);
        self.patch_rel32(je_as_ws2, as_ws);
        self.emit(&[0x31, 0xD2]);
        let as_next = self.code.len();
        for p in [jnz_as_n1, jmp_as_n1, jnz_as_n2, jnz_as_n3, jmp_as_n2] {
            self.patch_rel32(p, as_next);
        }
        self.emit(&[0x48, 0xFF, 0xC0]);
        let bk_as = self.emit_jmp_placeholder();
        self.patch_rel32(bk_as, as_loop);

        // Found quoted token
        let as_fq = self.code.len();
        self.patch_rel32(je_as_fq, as_fq);
        self.emit(&[0x48, 0xFF, 0xC0]); // skip opening quote
        self.emit(&[0x41, 0xB8, b'"', 0x00, 0x00, 0x00]); // delim = '"'
        let jmp_as_copy = self.emit_jmp_placeholder();
        // Found plain token
        let as_fp = self.code.len();
        self.patch_rel32(je_as_fp, as_fp);
        self.emit(&[0x41, 0xB8, b' ', 0x00, 0x00, 0x00]); // delim = ' ' (also stop on '\t'/0)
        let as_copy = self.code.len();
        self.patch_rel32(jmp_as_copy, as_copy);
        self.emit(&[0x48, 0x89, 0x45, 0xF0]); // [rbp-16] = start ptr
        self.emit(&[0x44, 0x89, 0x45, 0xE8]); // [rbp-24] = delim
        // Measure length
        self.emit(&[0x31, 0xC9]); // len = 0
        let as_len_loop = self.code.len();
        self.emit(&[0x44, 0x0F, 0xB6, 0x0C, 0x08]); // r9d = [rax+rcx]
        self.emit(&[0x45, 0x84, 0xC9]);
        let jz_as_lend = self.emit_jz_placeholder();
        self.emit(&[0x45, 0x38, 0xC1]); // cmp r9b, r8b
        let je_as_lend1 = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF8, b' ']);
        let jne_as_nt = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x41, 0x80, 0xF9, b'\t']);
        let je_as_lend2 = self.emit_jz_placeholder();
        let as_nt = self.code.len();
        self.patch_rel32(jne_as_nt, as_nt);
        self.emit(&[0x48, 0xFF, 0xC1]);
        let bk_as_len = self.emit_jmp_placeholder();
        self.patch_rel32(bk_as_len, as_len_loop);
        let as_lend = self.code.len();
        self.patch_rel32(jz_as_lend, as_lend);
        self.patch_rel32(je_as_lend1, as_lend);
        self.patch_rel32(je_as_lend2, as_lend);
        self.emit(&[0x48, 0x89, 0x4D, 0xE0]); // [rbp-32] = len
        self.emit(&[0x48, 0x8D, 0x51, 0x01]); // rdx = len + 1
        self.emit(&[0x31, 0xC9]);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit(&[0x48, 0x8B, 0x4D, 0xF0]); // rcx = start
        self.emit(&[0x4C, 0x8B, 0x55, 0xE0]); // r10 = len
        self.emit(&[0x45, 0x31, 0xC9]);       // r9 = 0
        let as_cp = self.code.len();
        self.emit(&[0x4D, 0x39, 0xD1]);
        let jge_as_cp = self.emit_jcc_placeholder(0x8D);
        self.emit(&[0x46, 0x0F, 0xB6, 0x04, 0x09]);
        self.emit(&[0x46, 0x88, 0x04, 0x08]);
        self.emit(&[0x49, 0xFF, 0xC1]);
        let bk_as_cp = self.emit_jmp_placeholder();
        self.patch_rel32(bk_as_cp, as_cp);
        let done_as_cp = self.code.len();
        self.patch_rel32(jge_as_cp, done_as_cp);
        self.emit(&[0x42, 0xC6, 0x04, 0x08, 0x00]); // NUL
        let jmp_as_ret = self.emit_jmp_placeholder();
        let as_miss = self.code.len();
        self.patch_rel32(jz_as_miss, as_miss);
        let (_, _) = self.intern_str("");
        self.emit_lea_str("");
        self.emit(&[0x48, 0x89, 0xC8]);
        let as_ret = self.code.len();
        self.patch_rel32(jmp_as_ret, as_ret);
        self.emit(&[0x48, 0x83, 0xC4, 0x40, 0x5D, 0xC3]);
    }

    fn emit_batteries_helpers(&mut self) {
        // Hand-rolled x86-64 runtime for the "batteries" string builtins.
        // Win64 ABI: rcx/rdx/r8/r9 = args, rax = return. Only volatile regs are clobbered.
        const RAX: u8 = 0;
        const RCX: u8 = 1;
        const RDX: u8 = 2;
        const R8: u8 = 8;
        const R9: u8 = 9;
        const R10: u8 = 10;
        const R11: u8 = 11;

        // 1. __kora_str_cmp(rcx = a, rdx = b) -> -1 | 0 | 1 (unsigned byte order, NULL = "")
        self.str_cmp_offset = self.code.len();
        self.emit_cmp_reg_imm32(RCX, 0);
        let jz_a = self.emit_jz_placeholder();
        let ja_done = self.emit_jmp_placeholder();
        let a_pos = self.code.len();
        self.patch_rel32(jz_a, a_pos);
        self.emit_lea_reg_str(RCX, "");
        let a_done = self.code.len();
        self.patch_rel32(ja_done, a_done);
        self.emit_cmp_reg_imm32(RDX, 0);
        let jz_b = self.emit_jz_placeholder();
        let jb_done = self.emit_jmp_placeholder();
        let b_pos = self.code.len();
        self.patch_rel32(jz_b, b_pos);
        self.emit_lea_reg_str(RDX, "");
        let b_done = self.code.len();
        self.patch_rel32(jb_done, b_done);
        let cmp_loop = self.code.len();
        self.emit_movzx_m8(RAX, RCX);
        self.emit_movzx_m8(R8, RDX);
        self.emit_cmp_reg_reg(RAX, R8); // cmp eax, r8d
        let jb_less = self.emit_jcc_placeholder(0x82);
        let ja_greater = self.emit_jcc_placeholder(0x87);
        self.emit_cmp_reg_imm32(RAX, 0);
        let jz_equal = self.emit_jz_placeholder();
        self.emit_inc_reg(RCX);
        self.emit_inc_reg(RDX);
        let back = self.emit_jmp_placeholder();
        self.patch_rel32(back, cmp_loop);
        let less = self.code.len();
        self.patch_rel32(jb_less, less);
        self.emit_mov_reg_imm32(RAX, -1);
        self.emit_u8(0xC3);
        let greater = self.code.len();
        self.patch_rel32(ja_greater, greater);
        self.emit(&[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]);
        let equal = self.code.len();
        self.patch_rel32(jz_equal, equal);
        self.emit(&[0x31, 0xC0, 0xC3]);

        // 2. __kora_str_find(rcx = hay, rdx = needle) -> index or -1
        self.str_find_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_mov_reg_to_rbp(-16, RDX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let jf_null1 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RDX, 0);
        let jf_null2 = self.emit_jz_placeholder();
        self.emit_mov_rbp_to_reg(RCX, -16);
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-24, RAX); // ln
        self.emit_mov_rbp_to_reg(RCX, -8);
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-32, RAX); // lh
        self.emit_mov_rbp_to_reg(RAX, -32);
        self.emit_alu_reg_rbp(0x2B, RAX, -24); // sub rax, [rbp-24] => max_i = lh - ln
        self.emit_mov_reg_to_rbp(-40, RAX);
        let jf_neg = self.emit_jcc_placeholder(0x88); // js notfound
        self.emit_mov_rbp_to_reg(RAX, -24);
        self.emit_cmp_reg_imm32(RAX, 0);
        let jf_nz = self.emit_jcc_placeholder(0x85);
        self.emit_xor_r32(RAX);
        self.emit_rt_epilogue();
        let jf_ln_nz = self.code.len();
        self.patch_rel32(jf_nz, jf_ln_nz);
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit_xor_r32(R9);
        let jf_outer = self.code.len();
        self.emit_alu_reg_rbp(0x3B, R9, -40); // cmp r9, [rbp-40]
        let jf_gt = self.emit_jcc_placeholder(0x8F); // jg notfound
        self.emit_mov_reg_from_reg(R10, R8);
        self.emit_mov_rbp_to_reg(R11, -16);
        self.emit_mov_rbp_to_reg(RDX, -24);
        let jf_inner = self.code.len();
        self.emit_cmp_reg_imm32(RDX, 0);
        let jf_found = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R10);
        self.emit_movzx_m8(RCX, R11);
        self.emit_cmp_reg_reg(RAX, RCX);
        let jf_next = self.emit_jcc_placeholder(0x85);
        self.emit_inc_reg(R10);
        self.emit_inc_reg(R11);
        self.emit_dec_reg(RDX);
        let jf_back_inner = self.emit_jmp_placeholder();
        self.patch_rel32(jf_back_inner, jf_inner);
        let jf_next_pos = self.code.len();
        self.patch_rel32(jf_next, jf_next_pos);
        self.emit_inc_reg(R8);
        self.emit_inc_reg(R9);
        let jf_back_outer = self.emit_jmp_placeholder();
        self.patch_rel32(jf_back_outer, jf_outer);
        let jf_found_pos = self.code.len();
        self.patch_rel32(jf_found, jf_found_pos);
        self.emit_mov_reg_from_reg(RAX, R9);
        self.emit_rt_epilogue();
        let jf_notfound = self.code.len();
        self.patch_rel32(jf_null1, jf_notfound);
        self.patch_rel32(jf_null2, jf_notfound);
        self.patch_rel32(jf_neg, jf_notfound);
        self.patch_rel32(jf_gt, jf_notfound);
        self.emit_mov_reg_imm32(RAX, -1);
        self.emit_rt_epilogue();

        // 3. __kora_str_starts(rcx = s, rdx = prefix) -> 0/1
        self.str_starts_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_mov_reg_to_rbp(-16, RDX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let js_null1 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RDX, 0);
        let js_null2 = self.emit_jz_placeholder();
        self.emit_mov_rbp_to_reg(RCX, -8);
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-24, RAX); // ls
        self.emit_mov_rbp_to_reg(RCX, -16);
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-32, RAX); // lp
        self.emit_mov_rbp_to_reg(RCX, -32);
        self.emit_alu_reg_rbp(0x3B, RCX, -24);
        let js_too_long = self.emit_jcc_placeholder(0x8F);
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit_mov_rbp_to_reg(R9, -16);
        self.emit_mov_rbp_to_reg(RDX, -32);
        let js_loop = self.code.len();
        self.emit_cmp_reg_imm32(RDX, 0);
        let js_ret1a = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R8);
        self.emit_movzx_m8(RCX, R9);
        self.emit_cmp_reg_reg(RAX, RCX);
        let js_ret0a = self.emit_jcc_placeholder(0x85);
        self.emit_inc_reg(R8);
        self.emit_inc_reg(R9);
        self.emit_dec_reg(RDX);
        let js_back = self.emit_jmp_placeholder();
        self.patch_rel32(js_back, js_loop);
        let js_ret1 = self.code.len();
        self.patch_rel32(js_ret1a, js_ret1);
        self.emit(&[0xB8, 0x01, 0x00, 0x00, 0x00]);
        self.emit_rt_epilogue();
        let js_ret0 = self.code.len();
        self.patch_rel32(js_null1, js_ret0);
        self.patch_rel32(js_null2, js_ret0);
        self.patch_rel32(js_too_long, js_ret0);
        self.patch_rel32(js_ret0a, js_ret0);
        self.emit(&[0x31, 0xC0]);
        self.emit_rt_epilogue();

        // 4. __kora_str_ends(rcx = s, rdx = suffix) -> 0/1
        self.str_ends_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_mov_reg_to_rbp(-16, RDX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let je_null1 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RDX, 0);
        let je_null2 = self.emit_jz_placeholder();
        self.emit_mov_rbp_to_reg(RCX, -8);
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-24, RAX); // ls
        self.emit_mov_rbp_to_reg(RCX, -16);
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-32, RAX); // lp
        self.emit_mov_rbp_to_reg(RCX, -32);
        self.emit_alu_reg_rbp(0x3B, RCX, -24);
        let je_too_long = self.emit_jcc_placeholder(0x8F);
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit_mov_rbp_to_reg(RAX, -24);
        self.emit_alu_reg_rbp(0x2B, RAX, -32); // rax = ls - lp
        self.emit(&[0x49, 0x01, 0xC0]); // add r8, rax
        self.emit_mov_rbp_to_reg(R9, -16);
        self.emit_mov_rbp_to_reg(RDX, -32);
        let je_loop = self.code.len();
        self.emit_cmp_reg_imm32(RDX, 0);
        let je_ret1a = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R8);
        self.emit_movzx_m8(RCX, R9);
        self.emit_cmp_reg_reg(RAX, RCX);
        let je_ret0a = self.emit_jcc_placeholder(0x85);
        self.emit_inc_reg(R8);
        self.emit_inc_reg(R9);
        self.emit_dec_reg(RDX);
        let je_back = self.emit_jmp_placeholder();
        self.patch_rel32(je_back, je_loop);
        let je_ret1 = self.code.len();
        self.patch_rel32(je_ret1a, je_ret1);
        self.emit(&[0xB8, 0x01, 0x00, 0x00, 0x00]);
        self.emit_rt_epilogue();
        let je_ret0 = self.code.len();
        self.patch_rel32(je_null1, je_ret0);
        self.patch_rel32(je_null2, je_ret0);
        self.patch_rel32(je_too_long, je_ret0);
        self.patch_rel32(je_ret0a, je_ret0);
        self.emit(&[0x31, 0xC0]);
        self.emit_rt_epilogue();

        // 5. __kora_str_upper(rcx = s) -> new string (ASCII a-z -> A-Z)
        self.str_upper_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let ju_null = self.emit_jz_placeholder();
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-16, RAX); // len
        self.emit_xor_r32(RCX);
        self.emit_mov_reg_from_reg(RDX, RAX);
        self.emit_inc_reg(RDX);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit_mov_reg_to_rbp(-24, RAX); // out
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit_mov_reg_from_reg(R9, RAX);
        self.emit_mov_rbp_to_reg(R10, -16);
        let ju_loop = self.code.len();
        self.emit_cmp_reg_imm32(R10, 0);
        let ju_done = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R8);
        self.emit_cmp_reg_imm32(RAX, 0x61);
        let ju_low1 = self.emit_jcc_placeholder(0x82);
        self.emit_cmp_reg_imm32(RAX, 0x7A);
        let ju_low2 = self.emit_jcc_placeholder(0x87);
        self.emit_sub_reg_imm32(RAX, 32);
        let ju_store = self.code.len();
        self.patch_rel32(ju_low1, ju_store);
        self.patch_rel32(ju_low2, ju_store);
        self.emit_store_m8(R9, RAX);
        self.emit_inc_reg(R8);
        self.emit_inc_reg(R9);
        self.emit_dec_reg(R10);
        let ju_back = self.emit_jmp_placeholder();
        self.patch_rel32(ju_back, ju_loop);
        let ju_done_pos = self.code.len();
        self.patch_rel32(ju_done, ju_done_pos);
        self.emit_xor_r32(RAX);
        self.emit_store_m8(R9, RAX);
        self.emit_mov_rbp_to_reg(RAX, -24);
        self.emit_rt_epilogue();
        let ju_null_pos = self.code.len();
        self.patch_rel32(ju_null, ju_null_pos);
        self.emit_lea_reg_str(RAX, "");
        self.emit_rt_epilogue();

        // 6. __kora_str_lower(rcx = s) -> new string (ASCII A-Z -> a-z)
        self.str_lower_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let jl_null = self.emit_jz_placeholder();
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_reg_to_rbp(-16, RAX);
        self.emit_xor_r32(RCX);
        self.emit_mov_reg_from_reg(RDX, RAX);
        self.emit_inc_reg(RDX);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit_mov_reg_to_rbp(-24, RAX);
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit_mov_reg_from_reg(R9, RAX);
        self.emit_mov_rbp_to_reg(R10, -16);
        let jl_loop = self.code.len();
        self.emit_cmp_reg_imm32(R10, 0);
        let jl_done = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R8);
        self.emit_cmp_reg_imm32(RAX, 0x41);
        let jl_low1 = self.emit_jcc_placeholder(0x82);
        self.emit_cmp_reg_imm32(RAX, 0x5A);
        let jl_low2 = self.emit_jcc_placeholder(0x87);
        self.emit_add_reg_imm32(RAX, 32);
        let jl_store = self.code.len();
        self.patch_rel32(jl_low1, jl_store);
        self.patch_rel32(jl_low2, jl_store);
        self.emit_store_m8(R9, RAX);
        self.emit_inc_reg(R8);
        self.emit_inc_reg(R9);
        self.emit_dec_reg(R10);
        let jl_back = self.emit_jmp_placeholder();
        self.patch_rel32(jl_back, jl_loop);
        let jl_done_pos = self.code.len();
        self.patch_rel32(jl_done, jl_done_pos);
        self.emit_xor_r32(RAX);
        self.emit_store_m8(R9, RAX);
        self.emit_mov_rbp_to_reg(RAX, -24);
        self.emit_rt_epilogue();
        let jl_null_pos = self.code.len();
        self.patch_rel32(jl_null, jl_null_pos);
        self.emit_lea_reg_str(RAX, "");
        self.emit_rt_epilogue();

        // 7. __kora_str_trim(rcx = s) -> new string (strips space, \t, \r, \n on both ends)
        self.str_trim_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let jt_null = self.emit_jz_placeholder();
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_mov_rbp_to_reg(R8, -8); // start ptr
        self.emit_mov_reg_from_reg(R10, RAX); // remaining = len
        // skip leading whitespace
        let jt_lws = self.code.len();
        self.emit_cmp_reg_imm32(R10, 0);
        let jt_lws_empty = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R8);
        self.emit_cmp_reg_imm32(RAX, 32);
        let jt_y1 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RAX, 9);
        let jt_y2 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RAX, 13);
        let jt_y3 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RAX, 10);
        let jt_y4 = self.emit_jz_placeholder();
        let jt_lws_done1 = self.emit_jmp_placeholder();
        let jt_lws_yes = self.code.len();
        self.patch_rel32(jt_y1, jt_lws_yes);
        self.patch_rel32(jt_y2, jt_lws_yes);
        self.patch_rel32(jt_y3, jt_lws_yes);
        self.patch_rel32(jt_y4, jt_lws_yes);
        self.emit_inc_reg(R8);
        self.emit_dec_reg(R10);
        let jt_lws_back = self.emit_jmp_placeholder();
        self.patch_rel32(jt_lws_back, jt_lws);
        let jt_lws_done = self.code.len();
        self.patch_rel32(jt_lws_empty, jt_lws_done);
        self.patch_rel32(jt_lws_done1, jt_lws_done);
        // r11 = end pointer = r8 + r10
        self.emit_lea_reg_add(R11, R8, R10);
        let jt_rws = self.code.len();
        self.emit_cmp_reg_reg(R11, R8);
        let jt_rws_done1 = self.emit_jcc_placeholder(0x8E); // jle done
        self.emit_dec_reg(R11);
        self.emit_movzx_m8(RAX, R11);
        self.emit_cmp_reg_imm32(RAX, 32);
        let jt_z1 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RAX, 9);
        let jt_z2 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RAX, 13);
        let jt_z3 = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RAX, 10);
        let jt_z4 = self.emit_jz_placeholder();
        self.emit_inc_reg(R11); // not whitespace: restore
        let jt_rws_done2 = self.emit_jmp_placeholder();
        let jt_rws_yes = self.code.len();
        self.patch_rel32(jt_z1, jt_rws_yes);
        self.patch_rel32(jt_z2, jt_rws_yes);
        self.patch_rel32(jt_z3, jt_rws_yes);
        self.patch_rel32(jt_z4, jt_rws_yes);
        let jt_rws_back = self.emit_jmp_placeholder();
        self.patch_rel32(jt_rws_back, jt_rws);
        let jt_rws_done = self.code.len();
        self.patch_rel32(jt_rws_done1, jt_rws_done);
        self.patch_rel32(jt_rws_done2, jt_rws_done);
        // new_len = r11 - r8
        self.emit_mov_reg_from_reg(RAX, R11);
        self.emit_sub_reg_reg(RAX, R8);
        self.emit_mov_reg_to_rbp(-24, RAX); // new_len
        self.emit_mov_reg_to_rbp(-32, R8); // start ptr
        // alloc new_len + 1
        self.emit_mov_reg_from_reg(RDX, RAX);
        self.emit_inc_reg(RDX);
        self.emit_xor_r32(RCX);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit_mov_reg_to_rbp(-40, RAX); // out
        self.emit_mov_rbp_to_reg(R8, -32);
        self.emit_mov_reg_from_reg(R9, RAX);
        self.emit_mov_rbp_to_reg(R10, -24);
        let jt_cp = self.code.len();
        self.emit_cmp_reg_imm32(R10, 0);
        let jt_cp_done = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R8);
        self.emit_store_m8(R9, RAX);
        self.emit_inc_reg(R8);
        self.emit_inc_reg(R9);
        self.emit_dec_reg(R10);
        let jt_cp_back = self.emit_jmp_placeholder();
        self.patch_rel32(jt_cp_back, jt_cp);
        let jt_cp_done_pos = self.code.len();
        self.patch_rel32(jt_cp_done, jt_cp_done_pos);
        self.emit_xor_r32(RAX);
        self.emit_store_m8(R9, RAX);
        self.emit_mov_rbp_to_reg(RAX, -40);
        self.emit_rt_epilogue();
        let jt_null_pos = self.code.len();
        self.patch_rel32(jt_null, jt_null_pos);
        self.emit_lea_reg_str(RAX, "");
        self.emit_rt_epilogue();

        // 8. __kora_str_repeat(rcx = s, rdx = n) -> s repeated n times (n <= 0 => "")
        self.str_repeat_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_mov_reg_to_rbp(-16, RDX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let jr_null = self.emit_jz_placeholder();
        self.emit_cmp_reg_imm32(RDX, 0);
        let jr_npos = self.emit_jcc_placeholder(0x8F); // jg n>0
        self.emit_lea_reg_str(RAX, "");
        self.emit_rt_epilogue();
        let jr_npos_pos = self.code.len();
        self.patch_rel32(jr_npos, jr_npos_pos);
        self.emit_call_rel(RelocTarget::StrLenHelper); // rcx = s still
        self.emit_mov_reg_to_rbp(-24, RAX); // ls
        self.emit_mov_rbp_to_reg(RDX, -16); // n
        self.emit_imul_rax_reg(RDX); // rax = ls * n
        self.emit_mov_reg_to_rbp(-32, RAX); // total
        self.emit_mov_reg_from_reg(RDX, RAX);
        self.emit_inc_reg(RDX);
        self.emit_xor_r32(RCX);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit_mov_reg_to_rbp(-40, RAX); // out
        self.emit_mov_reg_from_reg(R9, RAX); // dst cursor
        self.emit_mov_rbp_to_reg(R10, -16); // n count
        let jr_outer = self.code.len();
        self.emit_cmp_reg_imm32(R10, 0);
        let jr_done = self.emit_jz_placeholder();
        self.emit_mov_rbp_to_reg(R8, -8); // src
        self.emit_mov_rbp_to_reg(R11, -24); // inner count = ls
        let jr_inner = self.code.len();
        self.emit_cmp_reg_imm32(R11, 0);
        let jr_inner_done = self.emit_jz_placeholder();
        self.emit_movzx_m8(RAX, R8);
        self.emit_store_m8(R9, RAX);
        self.emit_inc_reg(R8);
        self.emit_inc_reg(R9);
        self.emit_dec_reg(R11);
        let jr_inner_back = self.emit_jmp_placeholder();
        self.patch_rel32(jr_inner_back, jr_inner);
        let jr_inner_done_pos = self.code.len();
        self.patch_rel32(jr_inner_done, jr_inner_done_pos);
        self.emit_dec_reg(R10);
        let jr_outer_back = self.emit_jmp_placeholder();
        self.patch_rel32(jr_outer_back, jr_outer);
        let jr_done_pos = self.code.len();
        self.patch_rel32(jr_done, jr_done_pos);
        self.emit_xor_r32(RAX);
        self.emit_store_m8(R9, RAX);
        self.emit_mov_rbp_to_reg(RAX, -40);
        self.emit_rt_epilogue();
        let jr_null_pos = self.code.len();
        self.patch_rel32(jr_null, jr_null_pos);
        self.emit_lea_reg_str(RAX, "");
        self.emit_rt_epilogue();

        // 9. __kora_str_char(rcx = s, rdx = i) -> 1-char string; PanicOob if i out of [0, len)
        self.str_char_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let jc_null = self.emit_jz_placeholder();
        self.emit_mov_reg_from_reg(R10, RDX);
        self.emit_mov_reg_to_rbp(-16, R10); // VirtualAlloc clobbers r10 (volatile), so spill the index
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_cmp_reg_reg(R10, RAX); // unsigned: negative i becomes huge => OOB
        self.emit_jmp_target(0x83, RelocTarget::PanicOob); // jae
        self.emit_xor_r32(RCX);
        self.emit_mov_reg_imm32(RDX, 2);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit_mov_rbp_to_reg(R10, -16);
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit(&[0x4D, 0x01, 0xD0]); // add r8, r10
        self.emit_movzx_m8(RCX, R8);
        self.emit_store_m8(RAX, RCX);
        self.emit_lea_reg_disp(R9, RAX, 1);
        self.emit_xor_r32(RCX);
        self.emit_store_m8(R9, RCX); // NUL terminator
        self.emit_rt_epilogue();
        let jc_null_pos = self.code.len();
        self.patch_rel32(jc_null, jc_null_pos);
        self.emit_lea_reg_str(RAX, "");
        self.emit_rt_epilogue();

        // 10. __kora_str_code(rcx = s, rdx = i) -> byte value at i; PanicOob if i out of [0, len)
        self.str_code_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_cmp_reg_imm32(RCX, 0);
        let jk_null = self.emit_jz_placeholder();
        self.emit_mov_reg_from_reg(R10, RDX);
        self.emit_call_rel(RelocTarget::StrLenHelper);
        self.emit_cmp_reg_reg(R10, RAX);
        self.emit_jmp_target(0x83, RelocTarget::PanicOob); // jae
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit(&[0x4D, 0x01, 0xD0]); // add r8, r10
        self.emit_movzx_m8(RAX, R8);
        self.emit_rt_epilogue();
        let jk_null_pos = self.code.len();
        self.patch_rel32(jk_null, jk_null_pos);
        self.emit_xor_r32(RAX);
        self.emit_rt_epilogue();

        // 11. __kora_str_from_code(rcx = code) -> 1-char string of byte (code & 0xFF)
        self.str_from_code_offset = self.code.len();
        self.emit_rt_prologue();
        self.emit_mov_reg_to_rbp(-8, RCX);
        self.emit_xor_r32(RCX);
        self.emit_mov_reg_imm32(RDX, 2);
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit_mov_rbp_to_reg(R8, -8);
        self.emit_store_m8(RAX, R8); // low byte of code
        self.emit_xor_r32(RCX);
        self.emit_lea_reg_disp(R9, RAX, 1);
        self.emit_store_m8(R9, RCX); // NUL terminator
        self.emit_rt_epilogue();
    }

    fn emit_phase2_helpers(&mut self) {
        // 1. __kora_delete_file(rcx = path) -> rax (0/1)
        self.delete_file_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x20]);
        self.emit_call_iat(IMP_DELETE_FILE_A);
        self.emit(&[0x85, 0xC0]); // test eax, eax
        self.emit(&[0x0F, 0x95, 0xC0]); // setne al
        self.emit(&[0x48, 0x0F, 0xB6, 0xC0]); // movzx rax, al
        self.emit(&[0x48, 0x83, 0xC4, 0x20, 0x5D, 0xC3]);

        // 2. __kora_env_get(rcx = name) -> rax (NUL-terminated string or "")
        self.env_get_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x40]);
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // [rbp-8] = name
        self.emit(&[0x31, 0xC9]);
        self.emit(&[0xBA, 0x00, 0x10, 0x00, 0x00]); // 4096 bytes
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit(&[0x48, 0x89, 0x45, 0xF0]); // [rbp-16] = buf
        self.emit(&[0x48, 0x8B, 0x4D, 0xF8]); // rcx = name
        self.emit(&[0x48, 0x89, 0xC2]);       // rdx = buf
        self.emit(&[0x41, 0xB8, 0x00, 0x10, 0x00, 0x00]); // r8d = 4096
        self.emit_call_iat(IMP_GET_ENV_VAR_A);
        self.emit(&[0x85, 0xC0]); // test eax, eax
        let jz_env_empty = self.emit_jz_placeholder();
        self.emit(&[0x48, 0x8B, 0x45, 0xF0]); // rax = buf
        let jmp_env_ret = self.emit_jmp_placeholder();
        let env_empty = self.code.len();
        self.patch_rel32(jz_env_empty, env_empty);
        let (_, _) = self.intern_str("");
        self.emit_lea_str("");
        self.emit(&[0x48, 0x89, 0xC8]);
        let env_ret = self.code.len();
        self.patch_rel32(jmp_env_ret, env_ret);
        self.emit(&[0x48, 0x83, 0xC4, 0x40, 0x5D, 0xC3]);

        // 3. __kora_input() -> rax (reads 1 line from stdin, strips \r\n)
        self.input_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x50]);
        self.emit(&[0x31, 0xC9]);
        self.emit(&[0xBA, 0x00, 0x10, 0x00, 0x00]); // 4096 bytes
        self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
        self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_VIRTUAL_ALLOC);
        self.emit(&[0x48, 0x85, 0xC0]);
        self.emit_jmp_target(0x84, RelocTarget::PanicAlloc);
        self.emit(&[0x48, 0x89, 0x45, 0xF8]); // [rbp-8] = buf
        self.emit(&[0xB9, 0xF6, 0xFF, 0xFF, 0xFF]); // STD_INPUT_HANDLE = -10
        self.emit_call_iat(IMP_GET_STD_HANDLE);
        self.emit(&[0x48, 0x89, 0x45, 0xF0]); // [rbp-16] = hStdin
        self.emit(&[0x48, 0xC7, 0x45, 0xE8, 0x00, 0x00, 0x00, 0x00]); // [rbp-24] = len = 0
        let in_loop = self.code.len();
        // if len >= 4095 break
        self.emit(&[0x48, 0x81, 0x7D, 0xE8]);
        self.emit_i32(4095);
        let jge_in_done = self.emit_jcc_placeholder(0x8D);
        // ReadFile(hStdin, buf + len, 1, &[rbp-32], NULL)
        self.emit(&[0x48, 0xC7, 0x45, 0xE0, 0x00, 0x00, 0x00, 0x00]);
        self.emit(&[0x48, 0x8B, 0x4D, 0xF0]);
        self.emit(&[0x48, 0x8B, 0x55, 0xF8]);
        self.emit(&[0x48, 0x03, 0x55, 0xE8]); // rdx = buf + len
        self.emit(&[0x41, 0xB8, 0x01, 0x00, 0x00, 0x00]); // r8d = 1
        self.emit(&[0x4C, 0x8D, 0x4D, 0xE0]); // r9 = &read
        self.emit(&[0x48, 0xC7, 0x44, 0x24, 0x20, 0x00, 0x00, 0x00, 0x00]);
        self.emit_call_iat(IMP_READ_FILE);
        self.emit(&[0x85, 0xC0]);
        let jz_in_done1 = self.emit_jz_placeholder();
        self.emit(&[0x83, 0x7D, 0xE0, 0x00]); // read == 0 -> EOF
        let jz_in_done2 = self.emit_jz_placeholder();
        // ch = buf[len]
        self.emit(&[0x48, 0x8B, 0x45, 0xF8]);
        self.emit(&[0x48, 0x8B, 0x4D, 0xE8]);
        self.emit(&[0x0F, 0xB6, 0x04, 0x08]); // eax = ch
        self.emit(&[0x3C, b'\n']);
        let je_in_done = self.emit_jz_placeholder();
        self.emit(&[0x3C, b'\r']);
        let je_in_skip = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xFF, 0x45, 0xE8]); // len++
        let in_skip = self.code.len();
        self.patch_rel32(je_in_skip, in_skip);
        let bk_in = self.emit_jmp_placeholder();
        self.patch_rel32(bk_in, in_loop);
        let in_done = self.code.len();
        for p in [jge_in_done, jz_in_done1, jz_in_done2, je_in_done] {
            self.patch_rel32(p, in_done);
        }
        self.emit(&[0x48, 0x8B, 0x45, 0xF8]); // rax = buf
        self.emit(&[0x48, 0x8B, 0x4D, 0xE8]); // rcx = len
        self.emit(&[0xC6, 0x04, 0x08, 0x00]); // NUL
        self.emit(&[0x48, 0x83, 0xC4, 0x50, 0x5D, 0xC3]);

        // Helper closure to load f64 immediate into an xmm reg via rax
        // 4. __kora_floor_f64(rcx = f64 bits) -> rax (f64 bits)
        self.floor_f64_offset = self.code.len();
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC1]); // movq xmm0, rcx
        self.emit(&[0xF2, 0x48, 0x0F, 0x2C, 0xC0]); // cvttsd2si rax, xmm0
        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC8]); // cvtsi2sd xmm1, rax
        self.emit(&[0x66, 0x0F, 0x2E, 0xC8]);       // ucomisd xmm1, xmm0
        let jbe_fl_ok = self.emit_jcc_placeholder(0x86); // if trunc <= x -> ok
        self.emit(&[0x48, 0xFF, 0xC8]);             // dec rax
        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC8]); // cvtsi2sd xmm1, rax
        let fl_ok = self.code.len();
        self.patch_rel32(jbe_fl_ok, fl_ok);
        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC8]); // movq rax, xmm1
        self.emit_u8(0xC3);

        // 5. __kora_exp_f64(rcx = f64 bits) -> rax (f64 bits)
        //    Range reduction: k = floor(x / ln2 + 0.5), r = x - k * ln2, deg-12 Horner
        self.exp_f64_offset = self.code.len();
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC1]); // movq xmm0, rcx (x)
        // Clamp x > 709.0 -> +inf
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(709.0f64.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = 709.0
        self.emit(&[0x66, 0x0F, 0x2E, 0xC1]);       // ucomisd xmm0, xmm1
        let jbe_exp_no_ovf = self.emit_jcc_placeholder(0x86);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(f64::INFINITY.to_bits() as i64);
        self.emit_u8(0xC3);
        let exp_no_ovf = self.code.len();
        self.patch_rel32(jbe_exp_no_ovf, exp_no_ovf);
        // Clamp x < -745.0 -> 0.0
        self.emit(&[0x48, 0xB8]);
        self.emit_i64((-745.0f64).to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = -745.0
        self.emit(&[0x66, 0x0F, 0x2E, 0xC1]);       // ucomisd xmm0, xmm1
        let jae_exp_no_udf = self.emit_jcc_placeholder(0x83);
        self.emit(&[0x48, 0x31, 0xC0]);             // 0.0
        self.emit_u8(0xC3);
        let exp_no_udf = self.code.len();
        self.patch_rel32(jae_exp_no_udf, exp_no_udf);

        // xmm2 = x * (1/ln2) + 0.5
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::LOG2_E.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = LOG2_E
        self.emit(&[0xF2, 0x0F, 0x59, 0xD0]);       // xmm2 = x * LOG2_E
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(0.5f64.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = 0.5
        self.emit(&[0xF2, 0x0F, 0x58, 0xD1]);       // xmm2 += 0.5
        // k = floor(xmm2) in r8
        self.emit(&[0xF2, 0x4C, 0x0F, 0x2C, 0xC2]); // cvttsd2si r8, xmm2
        self.emit(&[0xF2, 0x49, 0x0F, 0x2A, 0xC8]); // cvtsi2sd xmm1, r8
        self.emit(&[0x66, 0x0F, 0x2E, 0xCA]);       // ucomisd xmm1, xmm2
        let jbe_k_ok = self.emit_jcc_placeholder(0x86);
        self.emit(&[0x49, 0xFF, 0xC8]);             // dec r8
        self.emit(&[0xF2, 0x49, 0x0F, 0x2A, 0xC8]); // cvtsi2sd xmm1, r8
        let k_ok = self.code.len();
        self.patch_rel32(jbe_k_ok, k_ok);
        // r = x - k * LN2 in xmm0
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::LN_2.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = LN2
        self.emit(&[0xF2, 0x0F, 0x59, 0xCA]);       // xmm1 = k * LN2
        self.emit(&[0xF2, 0x0F, 0x5C, 0xC1]);       // xmm0 = r = x - k*LN2
        // Horner degree 12: acc = 1/12!
        let mut fact = 1.0f64;
        for i in 1..=12 {
            fact *= i as f64;
        }
        self.emit(&[0x48, 0xB8]);
        self.emit_i64((1.0f64 / fact).to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = 1/12!
        for k in (0..12).rev() {
            let mut f = 1.0f64;
            for i in 1..=k {
                f *= i as f64;
            }
            let c = if k == 0 { 1.0f64 } else { 1.0f64 / f };
            self.emit(&[0xF2, 0x0F, 0x59, 0xC8]); // mulsd xmm1, xmm0
            self.emit(&[0x48, 0xB8]);
            self.emit_i64(c.to_bits() as i64);
            self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // movq xmm2, rax
            self.emit(&[0xF2, 0x0F, 0x58, 0xCA]);       // addsd xmm1, xmm2
        }
        // Build 2^k safely (handle k < -1022 via split scaling)
        self.emit(&[0x49, 0x81, 0xF8]);
        self.emit_i32(-1022);
        let jge_norm = self.emit_jcc_placeholder(0x8D);
        // Subnormal: multiply by 2^(-512) then 2^(k+512)
        self.emit(&[0x49, 0x81, 0xC0]);
        self.emit_i32(512);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64((1023i64 - 512) << 52);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = 2^-512
        self.emit(&[0xF2, 0x0F, 0x59, 0xCA]);       // xmm1 *= 2^-512
        let exp_scale = self.code.len();
        self.patch_rel32(jge_norm, exp_scale);
        self.emit(&[0x49, 0x81, 0xC0]);
        self.emit_i32(1023);
        self.emit(&[0x49, 0xC1, 0xE0, 0x34]);       // shl r8, 52
        self.emit(&[0x66, 0x49, 0x0F, 0x6E, 0xD0]); // movq xmm2, r8
        self.emit(&[0xF2, 0x0F, 0x59, 0xCA]);       // mulsd xmm1, xmm2
        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC8]); // movq rax, xmm1
        self.emit_u8(0xC3);

        // 6. __kora_ln_f64(rcx = f64 bits) -> rax (f64 bits)
        self.ln_f64_offset = self.code.len();
        // Check x <= 0
        self.emit(&[0x48, 0x85, 0xC9]); // test rcx, rcx (sign bit)
        let js_ln_nan = self.emit_jcc_placeholder(0x88);
        let jz_ln_neg_inf = self.emit_jz_placeholder();
        // Extract exponent e = ((bits >> 52) & 0x7FF) - 1023 in r8
        self.emit(&[0x49, 0x89, 0xC8]);             // mov r8, rcx
        self.emit(&[0x49, 0xC1, 0xE8, 0x34]);       // shr r8, 52
        self.emit(&[0x49, 0x81, 0xE0]);
        self.emit_i32(0x7FF);
        self.emit(&[0x49, 0x81, 0xE8]);
        self.emit_i32(1023);
        // Normalize mantissa m in [1.0, 2.0)
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(0x000F_FFFF_FFFF_FFFFu64 as i64);
        self.emit(&[0x48, 0x21, 0xC1]);             // rcx &= mant_mask
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(0x3FF0_0000_0000_0000u64 as i64);
        self.emit(&[0x48, 0x09, 0xC1]);             // rcx |= 1.0
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC1]); // xmm0 = m
        // If m > sqrt(2), m *= 0.5 and e += 1 so |t| <= 0.1716
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::SQRT_2.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = sqrt(2)
        self.emit(&[0x66, 0x0F, 0x2E, 0xC1]);       // ucomisd xmm0, xmm1
        let jbe_m_ok = self.emit_jcc_placeholder(0x86);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(0.5f64.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = 0.5
        self.emit(&[0xF2, 0x0F, 0x59, 0xC1]);       // m *= 0.5
        self.emit(&[0x49, 0xFF, 0xC0]);             // e += 1
        let m_ok = self.code.len();
        self.patch_rel32(jbe_m_ok, m_ok);
        // t = (m - 1.0) / (m + 1.0) in xmm0
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(1.0f64.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = 1.0
        self.emit(&[0x66, 0x0F, 0x28, 0xC8]);       // movapd xmm1, xmm0
        self.emit(&[0xF2, 0x0F, 0x5C, 0xCA]);       // xmm1 = m - 1.0
        self.emit(&[0xF2, 0x0F, 0x58, 0xC2]);       // xmm0 = m + 1.0
        self.emit(&[0xF2, 0x0F, 0x5E, 0xC8]);       // xmm1 = t = (m-1)/(m+1)
        self.emit(&[0x66, 0x0F, 0x28, 0xC1]);       // xmm0 = t
        // t2 = t * t in xmm3
        self.emit(&[0x66, 0x0F, 0x28, 0xD9]);       // xmm3 = t
        self.emit(&[0xF2, 0x0F, 0x59, 0xD9]);       // xmm3 = t2
        // Horner over 1 + t2/3 + t2^2/5 + ... + t2^8/17 in xmm1
        self.emit(&[0x48, 0xB8]);
        self.emit_i64((1.0f64 / 17.0).to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = 1/17
        for denom in [15, 13, 11, 9, 7, 5, 3, 1] {
            self.emit(&[0xF2, 0x0F, 0x59, 0xCB]); // mulsd xmm1, xmm3 (acc *= t2)
            self.emit(&[0x48, 0xB8]);
            self.emit_i64((1.0f64 / denom as f64).to_bits() as i64);
            self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = 1/denom
            self.emit(&[0xF2, 0x0F, 0x58, 0xCA]);       // addsd xmm1, xmm2
        }
        // ln(m) = 2.0 * t * acc
        self.emit(&[0xF2, 0x0F, 0x59, 0xC8]);       // xmm1 = t * acc
        self.emit(&[0xF2, 0x0F, 0x58, 0xC9]);       // xmm1 = 2 * t * acc
        // + e * LN_2
        self.emit(&[0xF2, 0x49, 0x0F, 0x2A, 0xD0]); // cvtsi2sd xmm2, r8
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::LN_2.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD8]); // xmm3 = LN_2
        self.emit(&[0xF2, 0x0F, 0x59, 0xD3]);       // xmm2 = e * LN_2
        self.emit(&[0xF2, 0x0F, 0x58, 0xCA]);       // xmm1 += e * LN_2
        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC8]); // movq rax, xmm1
        self.emit_u8(0xC3);
        let ln_neg_inf = self.code.len();
        self.patch_rel32(jz_ln_neg_inf, ln_neg_inf);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(f64::NEG_INFINITY.to_bits() as i64);
        self.emit_u8(0xC3);
        let ln_nan = self.code.len();
        self.patch_rel32(js_ln_nan, ln_nan);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(f64::NAN.to_bits() as i64);
        self.emit_u8(0xC3);

        // 7. __kora_pow_f64(rcx = x, rdx = y) -> rax (exp(y * ln(x)))
        self.pow_f64_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x30]);
        // if y == 0.0 -> 1.0
        self.emit(&[0x48, 0x85, 0xD2]);
        let jnz_py_nz = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(1.0f64.to_bits() as i64);
        let jmp_pow_ret1 = self.emit_jmp_placeholder();
        let py_nz = self.code.len();
        self.patch_rel32(jnz_py_nz, py_nz);
        // if x == 0.0 -> 0.0
        self.emit(&[0x48, 0x85, 0xC9]);
        let jnz_px_nz = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x48, 0x31, 0xC0]);
        let jmp_pow_ret2 = self.emit_jmp_placeholder();
        let px_nz = self.code.len();
        self.patch_rel32(jnz_px_nz, px_nz);
        self.emit(&[0x48, 0x89, 0x55, 0xF8]); // [rbp-8] = y
        self.emit_call_rel(RelocTarget::LnF64Helper); // rax = ln(x)
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC0]); // xmm0 = ln(x)
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0x4D, 0xF8]); // xmm1 = y
        self.emit(&[0xF2, 0x0F, 0x59, 0xC1]);       // xmm0 = y * ln(x)
        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC1]); // rcx = y * ln(x)
        self.emit_call_rel(RelocTarget::ExpF64Helper); // rax = exp(...)
        let pow_ret = self.code.len();
        self.patch_rel32(jmp_pow_ret1, pow_ret);
        self.patch_rel32(jmp_pow_ret2, pow_ret);
        self.emit(&[0x48, 0x83, 0xC4, 0x30, 0x5D, 0xC3]);

        // 8. __kora_cos_f64(rcx = x) -> sin(x + PI/2)
        self.cos_f64_offset = self.code.len();
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC1]); // xmm0 = x
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::FRAC_PI_2.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = PI/2
        self.emit(&[0xF2, 0x0F, 0x58, 0xC1]);       // xmm0 = x + PI/2
        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC1]); // rcx = x + PI/2
        // fallthrough directly into __kora_sin_f64!

        // 9. __kora_sin_f64(rcx = x) -> rax (range-reduced deg-15 Horner Taylor)
        self.sin_f64_offset = self.code.len();
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC1]); // xmm0 = x
        // k = floor(x * (1/(2*PI)) + 0.5)
        self.emit(&[0x48, 0xB8]);
        self.emit_i64((1.0f64 / std::f64::consts::TAU).to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = 1/(2*PI)
        self.emit(&[0x66, 0x0F, 0x28, 0xCA]);       // xmm1 = 1/(2*PI)
        self.emit(&[0xF2, 0x0F, 0x59, 0xC8]);       // xmm1 = x / (2*PI)
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(0.5f64.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = 0.5
        self.emit(&[0xF2, 0x0F, 0x58, 0xCA]);       // xmm1 += 0.5
        self.emit(&[0xF2, 0x4C, 0x0F, 0x2C, 0xC1]); // cvttsd2si r8, xmm1
        self.emit(&[0xF2, 0x49, 0x0F, 0x2A, 0xD0]); // cvtsi2sd xmm2, r8
        self.emit(&[0x66, 0x0F, 0x2E, 0xD1]);       // ucomisd xmm2, xmm1
        let jbe_sk_ok = self.emit_jcc_placeholder(0x86);
        self.emit(&[0x49, 0xFF, 0xC8]);             // dec r8
        self.emit(&[0xF2, 0x49, 0x0F, 0x2A, 0xD0]); // cvtsi2sd xmm2, r8
        let sk_ok = self.code.len();
        self.patch_rel32(jbe_sk_ok, sk_ok);
        // r = x - k * TAU in xmm0 (in [-PI, PI])
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::TAU.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = TAU
        self.emit(&[0xF2, 0x0F, 0x59, 0xD1]);       // xmm2 = k * TAU
        self.emit(&[0xF2, 0x0F, 0x5C, 0xC2]);       // xmm0 = r
        // Fold to [-PI/2, PI/2]:
        // if r > PI/2 => r = PI - r
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::FRAC_PI_2.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = PI/2
        self.emit(&[0x66, 0x0F, 0x2E, 0xC1]);       // ucomisd xmm0, xmm1
        let jbe_not_hi = self.emit_jcc_placeholder(0x86);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(std::f64::consts::PI.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = PI
        self.emit(&[0xF2, 0x0F, 0x5C, 0xD0]);       // xmm2 = PI - r
        self.emit(&[0x66, 0x0F, 0x28, 0xC2]);       // xmm0 = PI - r
        let jmp_folded = self.emit_jmp_placeholder();
        let not_hi = self.code.len();
        self.patch_rel32(jbe_not_hi, not_hi);
        // if r < -PI/2 => r = -PI - r
        self.emit(&[0x48, 0xB8]);
        self.emit_i64((-std::f64::consts::FRAC_PI_2).to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = -PI/2
        self.emit(&[0x66, 0x0F, 0x2E, 0xC1]);       // ucomisd xmm0, xmm1
        let jae_folded = self.emit_jcc_placeholder(0x83);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64((-std::f64::consts::PI).to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = -PI
        self.emit(&[0xF2, 0x0F, 0x5C, 0xD0]);       // xmm2 = -PI - r
        self.emit(&[0x66, 0x0F, 0x28, 0xC2]);       // xmm0 = -PI - r
        let folded = self.code.len();
        self.patch_rel32(jmp_folded, folded);
        self.patch_rel32(jae_folded, folded);
        // r2 = r * r in xmm3
        self.emit(&[0x66, 0x0F, 0x28, 0xD8]);       // xmm3 = r
        self.emit(&[0xF2, 0x0F, 0x59, 0xD8]);       // xmm3 = r*r
        // Horner: 1 - r2/3! + r2^2/5! - r2^3/7! + r2^4/9! - r2^5/11! + r2^6/13! - r2^7/15!
        let coeffs: [(f64, i32); 8] = [
            (-1.0, 15), (1.0, 13), (-1.0, 11), (1.0, 9),
            (-1.0, 7),  (1.0, 5),  (-1.0, 3),  (1.0, 1),
        ];
        let fact_f64 = |n: i32| -> f64 { (1..=n).fold(1.0f64, |a, b| a * b as f64) };
        let c0 = coeffs[0].0 / fact_f64(coeffs[0].1);
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(c0.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = c0
        for &(sign, n) in &coeffs[1..] {
            self.emit(&[0xF2, 0x0F, 0x59, 0xCB]); // mulsd xmm1, xmm3
            self.emit(&[0x48, 0xB8]);
            self.emit_i64((sign / fact_f64(n)).to_bits() as i64);
            self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD0]); // xmm2 = c
            self.emit(&[0xF2, 0x0F, 0x58, 0xCA]);       // addsd xmm1, xmm2
        }
        self.emit(&[0xF2, 0x0F, 0x59, 0xC8]);       // xmm1 *= r
        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC8]); // movq rax, xmm1
        self.emit_u8(0xC3);
    }

    fn emit_print_f64_helper(&mut self) {
        // __kora_print_f64(rcx = IEEE-754 f64 bits) -> prints "[-]<int>.<6 digits>\n"
        self.print_f64_offset = self.code.len();
        // push rbp; mov rbp, rsp; sub rsp, 96 (text buf at [rbp-64..rbp])
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x60]);
        // r11 = negative flag
        self.emit(&[0x45, 0x31, 0xDB]); // xor r11d, r11d
        // test rcx, rcx ; jns .pos
        self.emit(&[0x48, 0x85, 0xC9]);
        let jns_pos = self.emit_jcc_placeholder(0x89);
        self.emit(&[0x41, 0xBB, 0x01, 0x00, 0x00, 0x00]); // mov r11d, 1
        self.emit(&[0x48, 0xB8]); // movabs rax, 0x7FFF_FFFF_FFFF_FFFF
        self.emit_i64(0x7FFF_FFFF_FFFF_FFFFu64 as i64);
        self.emit(&[0x48, 0x21, 0xC1]); // and rcx, rax
        let pos_off = self.code.len();
        self.patch_rel32(jns_pos, pos_off);
        // movq xmm0, rcx
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC1]);
        // cvttsd2si r8, xmm0  (integer part)
        self.emit(&[0xF2, 0x4C, 0x0F, 0x2C, 0xC0]);
        // cvtsi2sd xmm1, r8
        self.emit(&[0xF2, 0x49, 0x0F, 0x2A, 0xC8]);
        // subsd xmm0, xmm1 (fractional part in [0, 1))
        self.emit(&[0xF2, 0x0F, 0x5C, 0xC1]);
        // mulsd xmm0, 1000000.0
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(1_000_000.0f64.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // movq xmm1, rax
        self.emit(&[0xF2, 0x0F, 0x59, 0xC1]); // mulsd xmm0, xmm1
        // addsd xmm0, 0.5 (round to nearest)
        self.emit(&[0x48, 0xB8]);
        self.emit_i64(0.5f64.to_bits() as i64);
        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]);
        self.emit(&[0xF2, 0x0F, 0x58, 0xC1]);
        // cvttsd2si r9, xmm0 (frac digits 0..=1000000)
        self.emit(&[0xF2, 0x4C, 0x0F, 0x2C, 0xC8]);
        // Handle carry if frac == 1000000
        self.emit(&[0x49, 0x81, 0xF9]);
        self.emit_i32(1_000_000);
        let jl_nocarry = self.emit_jcc_placeholder(0x8C);
        self.emit(&[0x45, 0x31, 0xC9]); // xor r9d, r9d
        self.emit(&[0x49, 0xFF, 0xC0]); // inc r8
        let nocarry_off = self.code.len();
        self.patch_rel32(jl_nocarry, nocarry_off);

        // Build ASCII backwards at rcx cursor starting at [rbp - 1]
        self.emit(&[0x48, 0x8D, 0x4D, 0xFF]); // lea rcx, [rbp - 1]
        self.emit(&[0xC6, 0x01, 0x0A]); // mov byte [rcx], '\n'
        // 6 fractional digits from r9
        self.emit(&[0x4C, 0x89, 0xC8]); // mov rax, r9
        self.emit(&[0x41, 0xBA, 0x0A, 0x00, 0x00, 0x00]); // mov r10d, 10
        self.emit(&[0x48, 0xC7, 0x45, 0xA8, 0x06, 0x00, 0x00, 0x00]); // mov qword [rbp-88], 6
        let frac_loop = self.code.len();
        self.emit(&[0x48, 0xFF, 0xC9]); // dec rcx
        self.emit(&[0x48, 0x31, 0xD2]); // xor rdx, rdx
        self.emit(&[0x49, 0xF7, 0xF2]); // div r10
        self.emit(&[0x80, 0xC2, b'0']); // add dl, '0'
        self.emit(&[0x88, 0x11]); // mov [rcx], dl
        self.emit(&[0x48, 0xFF, 0x4D, 0xA8]); // dec qword [rbp-88]
        let jnz_frac = self.emit_jcc_placeholder(0x85);
        self.patch_rel32(jnz_frac, frac_loop);
        // Decimal point '.'
        self.emit(&[0x48, 0xFF, 0xC9]); // dec rcx
        self.emit(&[0xC6, 0x01, b'.']);
        // Integer part digits from r8
        self.emit(&[0x4C, 0x89, 0xC0]); // mov rax, r8
        let int_loop = self.code.len();
        self.emit(&[0x48, 0xFF, 0xC9]); // dec rcx
        self.emit(&[0x48, 0x31, 0xD2]); // xor rdx, rdx
        self.emit(&[0x49, 0xF7, 0xF2]); // div r10
        self.emit(&[0x80, 0xC2, b'0']); // add dl, '0'
        self.emit(&[0x88, 0x11]); // mov [rcx], dl
        self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
        let jnz_int = self.emit_jcc_placeholder(0x85);
        self.patch_rel32(jnz_int, int_loop);
        // Optional '-'
        self.emit(&[0x45, 0x85, 0xDB]); // test r11d, r11d
        let jz_sign = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xFF, 0xC9]); // dec rcx
        self.emit(&[0xC6, 0x01, b'-']);
        let sign_off = self.code.len();
        self.patch_rel32(jz_sign, sign_off);
        // Call __kora_print_str(rcx = ptr, rdx = rbp - rcx)
        self.emit(&[0x48, 0x89, 0xEA]); // mov rdx, rbp
        self.emit(&[0x48, 0x29, 0xCA]); // sub rdx, rcx
        self.emit_call_rel(RelocTarget::PrintStrHelper);
        self.emit(&[0x48, 0x83, 0xC4, 0x60, 0x5D, 0xC3]);
    }

    fn emit_panic_helpers(&mut self) {
        self.panic_oob_offset = self.emit_panic_stub("Kora panic: index hors bornes\n");
        self.panic_div0_offset = self.emit_panic_stub("Kora panic: division par zero\n");
        self.panic_alloc_offset = self.emit_panic_stub("Kora panic: allocation invalide\n");
        self.panic_requires_offset =
            self.emit_panic_stub("Kora panic: precondition non respectee (requires)\n");
        self.panic_stack_offset =
            self.emit_panic_stub("Kora panic: debordement de pile (recursion trop profonde)\n");
    }

    /// Incrémente le compteur de profondeur d'appel et panique (rc 101) au-delà de
    /// `MAX_CALL_DEPTH`, exactement comme la VM. Clobber rax (volatile, jamais un argument).
    fn emit_depth_enter(&mut self) {
        self.emit(&[0x48, 0x8B, 0x05]); // mov rax, [rip+depth]
        self.emit_bss_reloc(BSS_CALL_DEPTH_OFF);
        self.emit(&[0x48, 0xFF, 0xC0]); // inc rax
        self.emit(&[0x48, 0x89, 0x05]); // mov [rip+depth], rax
        self.emit_bss_reloc(BSS_CALL_DEPTH_OFF);
        self.emit(&[0x48, 0x3D]); // cmp rax, imm32
        self.emit_i32(MAX_CALL_DEPTH as i32);
        self.emit_jmp_target(0x87, RelocTarget::PanicStackOverflow); // ja (unsigned > 10000)
    }

    /// Décrémente le compteur de profondeur d'appel (sans toucher rax : valeur de retour).
    fn emit_depth_leave(&mut self) {
        self.emit(&[0x48, 0xFF, 0x0D]); // dec qword [rip+depth]
        self.emit_bss_reloc(BSS_CALL_DEPTH_OFF);
    }

    fn emit_cli_helpers(&mut self) {
        // __kora_arg_count() -> rax (counts whitespace/quote-delimited argv tokens from GetCommandLineA)
        self.arg_count_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x20]); // push rbp; mov rbp,rsp; sub rsp,32
        self.emit_call_iat(IMP_GET_COMMAND_LINE_A);
        // rsi-free: use rax=ptr, rcx=count, rdx=in_token, r8=in_quote
        self.emit(&[0x31, 0xC9]); // xor ecx, ecx (count)
        self.emit(&[0x31, 0xD2]); // xor edx, edx (in_token)
        self.emit(&[0x45, 0x31, 0xC0]); // xor r8d, r8d (in_quote)
        let loop_c = self.code.len();
        self.emit(&[0x44, 0x0F, 0xB6, 0x08]); // movzx r9d, byte [rax]
        self.emit(&[0x45, 0x85, 0xC9]); // test r9d, r9d
        let jz_done_c = self.emit_jz_placeholder();
        // If ch == '"' (34): toggle in_quote; if not in_token, start token & inc count
        self.emit(&[0x41, 0x80, 0xF9, 0x22]); // cmp r9b, '"'
        let jne_quote_c = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x41, 0x83, 0xF0, 0x01]); // xor r8d, 1
        self.emit(&[0x85, 0xD2]); // test edx, edx
        let jnz_next_c1 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]); // mov edx, 1
        self.emit(&[0x48, 0xFF, 0xC1]); // inc rcx
        let jmp_next_c1 = self.emit_jmp_placeholder();
        // Not quote:
        let not_quote_c = self.code.len();
        self.patch_rel32(jne_quote_c, not_quote_c);
        // If in_quote == 1: stay in token
        self.emit(&[0x45, 0x85, 0xC0]); // test r8d, r8d
        let jnz_next_c2 = self.emit_jcc_placeholder(0x85);
        // Check whitespace: ' ' (32) or '\t' (9)
        self.emit(&[0x41, 0x80, 0xF9, 0x20]); // cmp r9b, ' '
        let je_ws_c = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, 0x09]); // cmp r9b, '\t'
        let je_ws_c2 = self.emit_jz_placeholder();
        // Non-whitespace: if !in_token -> in_token=1; inc count
        self.emit(&[0x85, 0xD2]);
        let jnz_next_c3 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]);
        self.emit(&[0x48, 0xFF, 0xC1]);
        let jmp_next_c2 = self.emit_jmp_placeholder();
        let ws_c = self.code.len();
        self.patch_rel32(je_ws_c, ws_c);
        self.patch_rel32(je_ws_c2, ws_c);
        self.emit(&[0x31, 0xD2]); // in_token = 0
        let next_c = self.code.len();
        for p in [jnz_next_c1, jmp_next_c1, jnz_next_c2, jnz_next_c3, jmp_next_c2] {
            self.patch_rel32(p, next_c);
        }
        self.emit(&[0x48, 0xFF, 0xC0]); // inc rax
        let back_c = self.emit_jmp_placeholder();
        self.patch_rel32(back_c, loop_c);
        let done_c = self.code.len();
        self.patch_rel32(jz_done_c, done_c);
        self.emit(&[0x48, 0x89, 0xC8]); // mov rax, rcx
        self.emit(&[0x48, 0x83, 0xC4, 0x20, 0x5D, 0xC3]); // add rsp,32; pop rbp; ret

        // __kora_arg_int(rcx = target_idx) -> rax (signed decimal i64 of argv[target_idx], 0 if missing)
        self.arg_int_offset = self.code.len();
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x30]); // push rbp; mov rbp,rsp; sub rsp,48
        self.emit(&[0x48, 0x89, 0x4D, 0xF8]); // mov [rbp-8], rcx (target_idx)
        self.emit_call_iat(IMP_GET_COMMAND_LINE_A);
        // rax=ptr, r10=cur_token_idx (starts -1), rdx=in_token, r8=in_quote
        self.emit(&[0x49, 0xC7, 0xC2, 0xFF, 0xFF, 0xFF, 0xFF]); // mov r10, -1
        self.emit(&[0x31, 0xD2]); // in_token = 0
        self.emit(&[0x45, 0x31, 0xC0]); // in_quote = 0
        self.emit(&[0x4C, 0x8B, 0x5D, 0xF8]); // mov r11, [rbp-8] (target_idx)
        let loop_i = self.code.len();
        self.emit(&[0x44, 0x0F, 0xB6, 0x08]); // movzx r9d, byte [rax]
        self.emit(&[0x45, 0x85, 0xC9]);
        let jz_notfound = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, 0x22]); // '"'
        let jne_quote_i = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x41, 0x83, 0xF0, 0x01]);
        self.emit(&[0x85, 0xD2]);
        let jnz_next_i1 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]);
        self.emit(&[0x49, 0xFF, 0xC2]); // inc r10
        self.emit(&[0x4D, 0x39, 0xDA]); // cmp r10, r11
        let je_found_q = self.emit_jz_placeholder();
        let jmp_next_i1 = self.emit_jmp_placeholder();
        let not_quote_i = self.code.len();
        self.patch_rel32(jne_quote_i, not_quote_i);
        self.emit(&[0x45, 0x85, 0xC0]);
        let jnz_next_i2 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0x41, 0x80, 0xF9, 0x20]); // ' '
        let je_ws_i1 = self.emit_jz_placeholder();
        self.emit(&[0x41, 0x80, 0xF9, 0x09]); // '\t'
        let je_ws_i2 = self.emit_jz_placeholder();
        self.emit(&[0x85, 0xD2]);
        let jnz_next_i3 = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]);
        self.emit(&[0x49, 0xFF, 0xC2]); // inc r10
        self.emit(&[0x4D, 0x39, 0xDA]); // cmp r10, r11
        let je_found_p = self.emit_jz_placeholder();
        let jmp_next_i2 = self.emit_jmp_placeholder();
        let ws_i = self.code.len();
        self.patch_rel32(je_ws_i1, ws_i);
        self.patch_rel32(je_ws_i2, ws_i);
        self.emit(&[0x31, 0xD2]);
        let next_i = self.code.len();
        for p in [jnz_next_i1, jmp_next_i1, jnz_next_i2, jnz_next_i3, jmp_next_i2] {
            self.patch_rel32(p, next_i);
        }
        self.emit(&[0x48, 0xFF, 0xC0]);
        let back_i = self.emit_jmp_placeholder();
        self.patch_rel32(back_i, loop_i);

        // Found quote token -> advance past opening quote
        let found_q = self.code.len();
        self.patch_rel32(je_found_q, found_q);
        self.emit(&[0x48, 0xFF, 0xC0]); // inc rax
        // Found plain token -> parse optional '-' and digits
        let found_p = self.code.len();
        self.patch_rel32(je_found_p, found_p);
        self.emit(&[0x31, 0xC9]); // xor ecx, ecx (acc = 0)
        self.emit(&[0x31, 0xD2]); // xor edx, edx (neg = 0)
        self.emit(&[0x44, 0x0F, 0xB6, 0x08]); // movzx r9d, byte [rax]
        self.emit(&[0x41, 0x80, 0xF9, 0x2D]); // cmp r9b, '-'
        let jne_minus = self.emit_jcc_placeholder(0x85);
        self.emit(&[0xBA, 0x01, 0x00, 0x00, 0x00]); // neg = 1
        self.emit(&[0x48, 0xFF, 0xC0]); // inc rax
        let parse_loop = self.code.len();
        self.patch_rel32(jne_minus, parse_loop);
        self.emit(&[0x44, 0x0F, 0xB6, 0x08]); // movzx r9d, byte [rax]
        self.emit(&[0x41, 0x80, 0xF9, b'0']); // cmp r9b, '0'
        let jb_end = self.emit_jcc_placeholder(0x82);
        self.emit(&[0x41, 0x80, 0xF9, b'9']); // cmp r9b, '9'
        let ja_end = self.emit_jcc_placeholder(0x87);
        self.emit(&[0x41, 0x83, 0xE9, b'0' as u8]); // sub r9d, '0'
        self.emit(&[0x48, 0x6B, 0xC9, 0x0A]); // imul rcx, rcx, 10
        self.emit(&[0x4C, 0x01, 0xC9]); // add rcx, r9
        self.emit(&[0x48, 0xFF, 0xC0]); // inc rax
        let back_parse = self.emit_jmp_placeholder();
        self.patch_rel32(back_parse, parse_loop);
        let parse_end = self.code.len();
        self.patch_rel32(jb_end, parse_end);
        self.patch_rel32(ja_end, parse_end);
        self.emit(&[0x48, 0x89, 0xC8]); // mov rax, rcx
        self.emit(&[0x85, 0xD2]); // test edx, edx
        let jz_pos = self.emit_jz_placeholder();
        self.emit(&[0x48, 0xF7, 0xD8]); // neg rax
        let jmp_ret = self.emit_jmp_placeholder();
        let notfound = self.code.len();
        self.patch_rel32(jz_notfound, notfound);
        self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
        let ret_i = self.code.len();
        self.patch_rel32(jz_pos, ret_i);
        self.patch_rel32(jmp_ret, ret_i);
        self.emit(&[0x48, 0x83, 0xC4, 0x30, 0x5D, 0xC3]);
    }

    fn emit_jmp_target(&mut self, cc: u8, target: RelocTarget) {
        // jcc rel32 -> 0F cc disp32
        self.emit(&[0x0F, cc]);
        let patch_offset = self.code.len();
        self.emit_i32(0);
        self.relocs.push(PendingReloc {
            patch_offset,
            next_insn_offset: self.code.len(),
            target,
        });
    }

    fn emit_print_i64_helper(&mut self) {
        // __kora_print_i64(rcx = value) -> converts to decimal + '\n', calls __kora_print_str
        self.print_i64_offset = self.code.len();
        // push rbp; mov rbp, rsp; sub rsp, 64 (buffer at [rbp-32..rbp])
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x40]);
        // mov rax, rcx
        self.emit(&[0x48, 0x89, 0xC8]);
        // lea r8, [rbp-1]  (cursor moving backwards)
        self.emit(&[0x4C, 0x8D, 0x45, 0xFF]);
        // mov byte [r8], 10 ('\n')
        self.emit(&[0x41, 0xC6, 0x00, 0x0A]);
        // r9 = negative flag (0)
        self.emit(&[0x45, 0x31, 0xC9]);
        // test rax, rax ; jns .positive
        self.emit(&[0x48, 0x85, 0xC0, 0x79, 0x06]);
        // neg rax ; mov r9d, 1
        self.emit(&[0x48, 0xF7, 0xD8, 0x41, 0xB1, 0x01]);
        // .positive:
        // r10 = 10
        self.emit(&[0x41, 0xBA, 0x0A, 0x00, 0x00, 0x00]);
        // .loop:
        let loop_off = self.code.len();
        self.emit(&[0x49, 0xFF, 0xC8]); // dec r8
        self.emit(&[0x48, 0x31, 0xD2]); // xor rdx, rdx
        self.emit(&[0x49, 0xF7, 0xF2]); // div r10
        self.emit(&[0x80, 0xC2, b'0']); // add dl, '0'
        self.emit(&[0x41, 0x88, 0x10]); // mov [r8], dl
        self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
        // jnz .loop
        self.emit_u8(0x75);
        let rel = (loop_off as isize - (self.code.len() as isize + 1)) as i8;
        self.emit_u8(rel as u8);
        // test r9b, r9b ; jz .done (skip 7 bytes: 49 FF C8 41 C6 00 2D)
        self.emit(&[0x45, 0x84, 0xC9, 0x74, 0x07]);
        // dec r8 ; mov byte [r8], '-'
        self.emit(&[0x49, 0xFF, 0xC8, 0x41, 0xC6, 0x00, b'-']);
        // .done:
        // rcx = r8 (ptr)
        self.emit(&[0x4C, 0x89, 0xC1]);
        // rdx = rbp - r8 (len)
        self.emit(&[0x48, 0x89, 0xEA]); // mov rdx, rbp
        self.emit(&[0x4C, 0x29, 0xC2]); // sub rdx, r8
        self.emit_call_rel(RelocTarget::PrintStrHelper);
        self.emit(&[0x48, 0x83, 0xC4, 0x40, 0x5D, 0xC3]);
    }

    fn alloc_local(&mut self, name: &str, ty: Type) -> i32 {
        let slot = -self.next_local_offset;
        self.next_local_offset += 8;
        if self.next_local_offset - 8 > self.max_frame_size {
            self.max_frame_size = self.next_local_offset - 8;
        }
        self.locals.insert(name.to_string(), (slot, ty));
        slot
    }

    fn alloc_anon_slot(&mut self) -> i32 {
        let slot = -self.next_local_offset;
        self.next_local_offset += 8;
        if self.next_local_offset - 8 > self.max_frame_size {
            self.max_frame_size = self.next_local_offset - 8;
        }
        slot
    }

    fn emit_load_slot(&mut self, slot: i32) {
        // mov rax, [rbp + slot]
        self.emit(&[0x48, 0x8B, 0x85]);
        self.emit_i32(slot);
    }

    fn emit_store_slot(&mut self, slot: i32) {
        // mov [rbp + slot], rax
        self.emit(&[0x48, 0x89, 0x85]);
        self.emit_i32(slot);
    }

    fn emit_push_reg(&mut self, reg: u8) {
        if reg >= 8 {
            self.emit_u8(0x41);
        }
        self.emit_u8(0x50 + (reg & 7));
    }

    fn emit_pop_reg(&mut self, reg: u8) {
        if reg >= 8 {
            self.emit_u8(0x41);
        }
        self.emit_u8(0x58 + (reg & 7));
    }

    fn emit_mov_rax_from_reg(&mut self, reg: u8) {
        // mov rax, reg
        self.emit(&[rex(1, reg >> 3, 0, 0), 0x89, 0xC0 | ((reg & 7) << 3)]);
    }

    fn emit_mov_reg_from_rax(&mut self, reg: u8) {
        // mov reg, rax
        self.emit(&[rex(1, 0, 0, reg >> 3), 0x89, 0xC0 | (reg & 7)]);
    }

    fn emit_mov_reg_from_reg(&mut self, dst: u8, src: u8) {
        // mov dst, src
        self.emit(&[rex(1, src >> 3, 0, dst >> 3), 0x89, 0xC0 | ((src & 7) << 3) | (dst & 7)]);
    }

    fn emit_inc_reg(&mut self, reg: u8) {
        self.emit(&[rex(1, 0, 0, reg >> 3), 0xFF, 0xC0 | (reg & 7)]);
    }

    fn emit_dec_reg(&mut self, reg: u8) {
        self.emit(&[rex(1, 0, 0, reg >> 3), 0xFF, 0xC8 | (reg & 7)]);
    }

    fn emit_add_reg_imm32(&mut self, reg: u8, imm: i32) {
        if (-128..=127).contains(&imm) {
            self.emit(&[rex(1, 0, 0, reg >> 3), 0x83, 0xC0 | (reg & 7), imm as i8 as u8]);
        } else {
            self.emit(&[rex(1, 0, 0, reg >> 3), 0x81, 0xC0 | (reg & 7)]);
            self.emit_i32(imm);
        }
    }

    fn emit_sub_reg_imm32(&mut self, reg: u8, imm: i32) {
        if (-128..=127).contains(&imm) {
            self.emit(&[rex(1, 0, 0, reg >> 3), 0x83, 0xE8 | (reg & 7), imm as i8 as u8]);
        } else {
            self.emit(&[rex(1, 0, 0, reg >> 3), 0x81, 0xE8 | (reg & 7)]);
            self.emit_i32(imm);
        }
    }

    fn emit_add_rax_reg(&mut self, reg: u8) {
        self.emit(&[rex(1, reg >> 3, 0, 0), 0x01, 0xC0 | ((reg & 7) << 3)]);
    }

    fn emit_sub_rax_reg(&mut self, reg: u8) {
        self.emit(&[rex(1, reg >> 3, 0, 0), 0x29, 0xC0 | ((reg & 7) << 3)]);
    }

    fn emit_imul_rax_reg(&mut self, reg: u8) {
        self.emit(&[rex(1, 0, 0, reg >> 3), 0x0F, 0xAF, 0xC0 | (reg & 7)]);
    }

    fn emit_cmp_rax_reg(&mut self, reg: u8) {
        self.emit(&[rex(1, reg >> 3, 0, 0), 0x39, 0xC0 | ((reg & 7) << 3)]);
    }

    fn emit_cmp_reg_imm32(&mut self, reg: u8, imm: i32) {
        if imm == 0 {
            self.emit(&[rex(1, reg >> 3, 0, reg >> 3), 0x85, 0xC0 | ((reg & 7) << 3) | (reg & 7)]);
        } else if (-128..=127).contains(&imm) {
            self.emit(&[rex(1, 0, 0, reg >> 3), 0x83, 0xF8 | (reg & 7), imm as i8 as u8]);
        } else {
            self.emit(&[rex(1, 0, 0, reg >> 3), 0x81, 0xF8 | (reg & 7)]);
            self.emit_i32(imm);
        }
    }

    fn emit_cmp_reg_reg(&mut self, lhs: u8, rhs: u8) {
        self.emit(&[rex(1, rhs >> 3, 0, lhs >> 3), 0x39, 0xC0 | ((rhs & 7) << 3) | (lhs & 7)]);
    }

    fn emit_sub_reg_reg(&mut self, dst: u8, src: u8) {
        // sub dst, src
        self.emit(&[rex(1, src >> 3, 0, dst >> 3), 0x29, 0xC0 | ((src & 7) << 3) | (dst & 7)]);
    }

    fn emit_imul_reg_reg(&mut self, dst: u8, src: u8) {
        // imul dst, src
        self.emit(&[rex(1, dst >> 3, 0, src >> 3), 0x0F, 0xAF, 0xC0 | ((dst & 7) << 3) | (src & 7)]);
    }

    fn emit_lea_reg_disp(&mut self, dst: u8, base: u8, disp: i32) {
        // lea dst, [base + disp]  (1 instruction, zero flags modified!)
        let r = (dst >> 3) & 1;
        let b = (base >> 3) & 1;
        let rm = base & 7;
        let regf = (dst & 7) << 3;
        let rx = rex(1, r, 0, b);
        if rm == 4 {
            // rsp / r12 require a SIB byte (0x24 = no index, base rsp/r12)
            if disp == 0 {
                self.emit(&[rx, 0x8D, 0x04 | regf, 0x24]);
            } else if (-128..=127).contains(&disp) {
                self.emit(&[rx, 0x8D, 0x44 | regf, 0x24, disp as i8 as u8]);
            } else {
                self.emit(&[rx, 0x8D, 0x84 | regf, 0x24]);
                self.emit_i32(disp);
            }
        } else if disp == 0 && rm != 5 {
            self.emit(&[rx, 0x8D, regf | rm]);
        } else if (-128..=127).contains(&disp) {
            self.emit(&[rx, 0x8D, 0x40 | regf | rm, disp as i8 as u8]);
        } else {
            self.emit(&[rx, 0x8D, 0x80 | regf | rm]);
            self.emit_i32(disp);
        }
    }

    fn emit_lea_reg_add(&mut self, dst: u8, base: u8, index: u8) {
        // lea dst, [base + index]  (handles rbp/r13 base needing disp8=0)
        let r = (dst >> 3) & 1;
        let x = (index >> 3) & 1;
        let b = (base >> 3) & 1;
        let sib = ((index & 7) << 3) | (base & 7);
        if (base & 7) == 5 {
            self.emit(&[rex(1, r, x, b), 0x8D, 0x44 | ((dst & 7) << 3), sib, 0x00]);
        } else {
            self.emit(&[rex(1, r, x, b), 0x8D, 0x04 | ((dst & 7) << 3), sib]);
        }
    }

    fn emit_mov_reg_imm32(&mut self, dst: u8, imm: i32) {
        // mov dst, imm32 (sign-extended to 64-bit via REX.W C7 /0)
        self.emit(&[rex(1, 0, 0, dst >> 3), 0xC7, 0xC0 | (dst & 7)]);
        self.emit_i32(imm);
    }

    fn emit_cmovcc_rr(&mut self, cc: u8, dst: u8, src: u8) {
        // cmovcc dst, src
        self.emit(&[
            rex(1, dst >> 3, 0, src >> 3),
            0x0F,
            cc,
            0xC0 | ((dst & 7) << 3) | (src & 7),
        ]);
    }

    // ---- Small x86-64 emitters used by the "batteries" runtime helpers ----
    fn emit_mov_reg_to_rbp(&mut self, disp: i32, reg: u8) {
        // mov [rbp + disp8], reg
        self.emit(&[
            rex(1, reg >> 3, 0, 0),
            0x89,
            0x45 | ((reg & 7) << 3),
            disp as i8 as u8,
        ]);
    }

    fn emit_mov_rbp_to_reg(&mut self, reg: u8, disp: i32) {
        // mov reg, [rbp + disp8]
        self.emit(&[
            rex(1, reg >> 3, 0, 0),
            0x8B,
            0x45 | ((reg & 7) << 3),
            disp as i8 as u8,
        ]);
    }

    fn emit_alu_reg_rbp(&mut self, opcode: u8, reg: u8, disp: i32) {
        // op reg, [rbp + disp8]   (opcode: 0x03 add, 0x2B sub, 0x3B cmp, 0x0B or)
        self.emit(&[
            rex(1, reg >> 3, 0, 0),
            opcode,
            0x45 | ((reg & 7) << 3),
            disp as i8 as u8,
        ]);
    }

    fn emit_movzx_m8(&mut self, dst: u8, base: u8) {
        // movzx dst32, byte [base]
        self.emit(&[
            rex(0, dst >> 3, 0, base >> 3),
            0x0F,
            0xB6,
            ((dst & 7) << 3) | (base & 7),
        ]);
    }

    fn emit_store_m8(&mut self, base: u8, src: u8) {
        // mov byte [base], src8
        if src >= 4 || base >= 8 {
            self.emit_u8(rex(0, src >> 3, 0, base >> 3));
        }
        self.emit(&[0x88, ((src & 7) << 3) | (base & 7)]);
    }

    fn emit_xor_r32(&mut self, reg: u8) {
        // xor reg32, reg32 (zero-extends to 64-bit)
        self.emit(&[
            rex(0, reg >> 3, 0, reg >> 3),
            0x31,
            0xC0 | ((reg & 7) << 3) | (reg & 7),
        ]);
    }

    fn emit_rt_prologue(&mut self) {
        // push rbp; mov rbp, rsp; sub rsp, 0x40
        self.emit(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x83, 0xEC, 0x40]);
    }

    fn emit_rt_epilogue(&mut self) {
        // leave; ret
        self.emit(&[0xC9, 0xC3]);
    }

    /// True if `arr[idx_expr]` is proven in-bounds at this point (flow-local var proof or
    /// statement-local hoisted window proof). For variables the raw variable name is the
    /// canonical key; for compound index expressions `index_expr_key` is used.
    fn index_is_checked(&self, arr: &str, idx_expr: &Expr) -> bool {
        let Some(k) = index_expr_key(idx_expr) else {
            return false;
        };
        if self.checked_indices.contains(&(arr.to_string(), k.clone())) {
            return true;
        }
        if !self.checked_expr_indices.is_empty()
            && self.checked_expr_indices.contains(&(arr.to_string(), k))
        {
            return true;
        }
        false
    }

    /// Records a proven in-bounds access for the current straight-line flow. Compound index
    /// expressions are recorded under their canonical key and invalidated whenever any variable
    /// mentioned in the key is assigned.
    fn mark_index_checked(&mut self, arr: &str, idx_expr: &Expr) {
        if let Expr::Var(v, _) = idx_expr {
            self.checked_indices.insert((arr.to_string(), v.clone()));
        } else if let Some(k) = index_expr_key(idx_expr) {
            self.checked_indices.insert((arr.to_string(), k));
        }
    }

    /// Drops every in-bounds proof whose index key mentions `name` (assigned or rebound).
    fn invalidate_checked_var(&mut self, name: &str) {
        self.checked_indices.retain(|(_, iv)| !key_mentions_var(iv, name));
    }

    /// Statement-level bounds-check window hoisting.
    /// For a store `arr[idx] = value`, collects every `arr[e]` access in `idx` and `value`.
    /// If they all share one base variable `b` (pinned in a GPR) with offsets that are compile-time
    /// constants (literal or immutable `let`) or other pinned GPR variables, emits ONE interval
    /// check covering `[b + min_offset, b + max_offset]` (2 unsigned compares) and records every
    /// access key as proven in-bounds for the rest of the statement.
    fn try_hoist_window_bounds(
        &mut self,
        arr: &str,
        idx_expr: &Expr,
        value: &Expr,
        op: AssignOp,
    ) -> bool {
        if op != AssignOp::Assign || expr_has_call(value) || expr_has_call(idx_expr) {
            return false;
        }
        if self.narrow_u8_vecs.contains(arr) {
            return false;
        }
        if !self.vec_len_regs.contains_key(arr) && !self.vec_len_slots.contains_key(arr) {
            return false;
        }
        let mut indices: Vec<&Expr> = Vec::new();
        indices.push(idx_expr);
        collect_arr_index_exprs(value, arr, &mut indices);
        if indices.len() < 2 {
            return false;
        }
        let mut base_name: Option<String> = None;
        let mut parsed: Vec<(&Expr, Vec<(i8, OffAtom)>)> = Vec::with_capacity(indices.len());
        let mut has_offset = false;
        for &e in &indices {
            let Some((b, atoms)) = decompose_index_expr(e) else {
                return false;
            };
            if let Some(ref bn) = base_name {
                if *bn != b {
                    return false;
                }
            } else {
                base_name = Some(b);
            }
            if !atoms.is_empty() {
                has_offset = true;
            }
            parsed.push((e, atoms));
        }
        if !has_offset {
            return false;
        }
        let Some(base_name) = base_name else {
            return false;
        };
        let Some(&base_reg) = self.var_regs.get(&base_name) else {
            return false;
        };
        // Every access needs a canonical key (identical to what the access sites compute).
        let mut keys = Vec::with_capacity(parsed.len());
        for (e, _) in &parsed {
            let Some(k) = index_expr_key(e) else {
                return false;
            };
            keys.push((arr.to_string(), k));
        }
        let mut c_lo: i64 = 0;
        let mut c_hi: i64 = 0;
        let mut dyn_terms: Vec<(i8, u8)> = Vec::new();
        for (_, atoms) in &parsed {
            for (sign, atom) in atoms {
                match atom {
                    OffAtom::Const(c) => {
                        let val = if *sign < 0 { c.wrapping_neg() } else { *c };
                        c_lo = c_lo.min(val);
                        c_hi = c_hi.max(val);
                    }
                    OffAtom::Var(v) => {
                        if let Some(&kv) = self.const_ints.get(v) {
                            let val = if *sign < 0 { kv.wrapping_neg() } else { kv };
                            c_lo = c_lo.min(val);
                            c_hi = c_hi.max(val);
                        } else if let Some(&r) = self.var_regs.get(v) {
                            dyn_terms.push((*sign, r));
                        } else {
                            return false;
                        }
                    }
                }
            }
        }
        if c_lo < i32::MIN as i64 || c_hi > i32::MAX as i64 {
            return false;
        }
        // Scratch registers r8 (lo offset), r9 (hi offset), r10 (temp): all caller-saved and dead
        // at statement start. Base and offset variables are callee-saved pinned GPRs.
        self.emit_mov_reg_imm32(8, c_lo as i32);
        self.emit_mov_reg_imm32(9, c_hi as i32);
        for (sign, reg) in dyn_terms {
            let src = if sign > 0 {
                reg
            } else {
                self.emit_mov_reg_from_reg(10, reg);
                self.emit(&[0x49, 0xF7, 0xDA]); // neg r10
                10
            };
            self.emit_cmp_reg_reg(8, src);
            self.emit_cmovcc_rr(0x4F, 8, src); // r8 = min(r8, src)   (cmovg)
            self.emit_cmp_reg_reg(9, src);
            self.emit_cmovcc_rr(0x4C, 9, src); // r9 = max(r9, src)   (cmovl)
        }
        self.emit_lea_reg_add(8, base_reg, 8); // r8 = base + lo_off
        self.emit_lea_reg_add(9, base_reg, 9); // r9 = base + hi_off
        self.emit_bounds_check_reg(arr, 8);
        self.emit_bounds_check_reg(arr, 9);
        for k in keys {
            self.checked_expr_indices.insert(k);
        }
        true
    }

    /// Fast path: compile an integer expression directly into `dst` GPR without going through `rax`
    /// or stack slots. Returns `Ok(true)` if handled.
    fn try_compile_int_to_reg(&mut self, expr: &Expr, dst: u8) -> Result<bool, String> {
        match expr {
            Expr::Int(imm, _) if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 => {
                self.emit_mov_reg_imm32(dst, *imm as i32);
                Ok(true)
            }
            Expr::Var(v, _) => {
                if let Some(&src) = self.var_regs.get(v) {
                    if src != dst {
                        self.emit_mov_reg_from_reg(dst, src);
                    }
                    Ok(true)
                } else if let Some(&k) = self.const_ints.get(v) {
                    if k >= i32::MIN as i64 && k <= i32::MAX as i64 {
                        self.emit_mov_reg_imm32(dst, k as i32);
                        Ok(true)
                    } else {
                        Ok(false)
                    }
                } else {
                    Ok(false)
                }
            }
            Expr::Index { obj, index, .. } if dst != 0 => {
                let Expr::Var(arr_name, _) = obj.as_ref() else {
                    return Ok(false);
                };
                let Some((arr_slot, arr_ty)) = self.locals.get(arr_name).cloned() else {
                    return Ok(false);
                };
                if !matches!(arr_ty, Type::Array(ref inner) if !inner.is_float()) {
                    return Ok(false);
                }
                // Skip cases where compiling the index could clobber dst: dst is callee-saved, safe.
                let ireg = if let Expr::Var(idx_var, _) = index.as_ref() {
                    if let Some(&r) = self.var_regs.get(idx_var) {
                        if !self.index_is_checked(arr_name, index) {
                            self.emit_bounds_check_reg(arr_name, r);
                            self.mark_index_checked(arr_name, index);
                        }
                        r
                    } else {
                        self.compile_expr(index)?;
                        if !self.index_is_checked(arr_name, index) {
                            self.emit_bounds_check_reg(arr_name, 0);
                            self.mark_index_checked(arr_name, index);
                        }
                        0u8
                    }
                } else if self.infer_expr_type(index).is_float() {
                    return Ok(false);
                } else {
                    if !self.try_compile_int_to_reg(index, 0)? {
                        self.compile_expr(index)?;
                    }
                    if !self.index_is_checked(arr_name, index) {
                        self.emit_bounds_check_reg(arr_name, 0);
                        self.mark_index_checked(arr_name, index);
                    }
                    0u8
                };
                let is_u8 = self.narrow_u8_vecs.contains(arr_name);
                let (base_reg, need_disp0) = if let Some(&br) = self.var_regs.get(arr_name) {
                    (br, (br & 7) == 5)
                } else {
                    self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+arr_slot]
                    self.emit_i32(arr_slot);
                    (2u8, false)
                };
                let modrm = (if need_disp0 { 0x44 } else { 0x04 }) | ((dst & 7) << 3);
                let sib = (if is_u8 { 0x00 } else { 0xC0 }) | ((ireg & 7) << 3) | (base_reg & 7);
                if is_u8 {
                    self.emit(&[rex(0, dst >> 3, ireg >> 3, base_reg >> 3), 0x0F, 0xB6, modrm, sib]);
                } else {
                    self.emit(&[rex(1, dst >> 3, ireg >> 3, base_reg >> 3), 0x8B, modrm, sib]);
                }
                if need_disp0 {
                    self.emit_u8(0x00);
                }
                Ok(true)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                match (op, lhs.as_ref(), rhs.as_ref()) {
                    (BinOp::Add, Expr::Var(a, _), Expr::Int(imm, _))
                        if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 =>
                    {
                        if let Some(&areg) = self.var_regs.get(a) {
                            self.emit_lea_reg_disp(dst, areg, *imm as i32);
                            return Ok(true);
                        }
                        Ok(false)
                    }
                    (BinOp::Add, Expr::Var(a, _), Expr::Var(b, _)) => {
                        if let (Some(&areg), Some(&breg)) = (self.var_regs.get(a), self.var_regs.get(b)) {
                            self.emit_lea_reg_add(dst, areg, breg);
                            return Ok(true);
                        }
                        Ok(false)
                    }
                    (BinOp::Add, Expr::Int(imm, _), Expr::Var(b, _))
                        if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 =>
                    {
                        if let Some(&breg) = self.var_regs.get(b) {
                            self.emit_lea_reg_disp(dst, breg, *imm as i32);
                            return Ok(true);
                        }
                        Ok(false)
                    }
                    (BinOp::Sub, Expr::Var(a, _), Expr::Int(imm, _))
                        if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 =>
                    {
                        if let (Some(&areg), Some(neg)) = (self.var_regs.get(a), (0i32).checked_sub(*imm as i32)) {
                            self.emit_lea_reg_disp(dst, areg, neg);
                            return Ok(true);
                        }
                        Ok(false)
                    }
                    (BinOp::Sub, Expr::Var(a, _), Expr::Var(b, _)) => {
                        if let (Some(&areg), Some(&breg)) = (self.var_regs.get(a), self.var_regs.get(b)) {
                            if dst == breg {
                                return Ok(false);
                            }
                            if areg != dst {
                                self.emit_mov_reg_from_reg(dst, areg);
                            }
                            self.emit_sub_reg_reg(dst, breg);
                            return Ok(true);
                        }
                        Ok(false)
                    }
                    (BinOp::Mul, Expr::Var(a, _), Expr::Var(b, _)) => {
                        if let (Some(&areg), Some(&breg)) = (self.var_regs.get(a), self.var_regs.get(b)) {
                            if dst == breg {
                                return Ok(false);
                            }
                            if areg != dst {
                                self.emit_mov_reg_from_reg(dst, areg);
                            }
                            self.emit_imul_reg_reg(dst, breg);
                            return Ok(true);
                        }
                        Ok(false)
                    }
                    _ => Ok(false),
                }
            }
            _ => Ok(false),
        }
    }

    fn emit_load_var_to_rax(&mut self, name: &str, slot: i32) {
        if let Some(&xreg) = self.var_xmm.get(name) {
            self.emit_movq_gpr_xmm(0, xreg);
        } else if let Some(&reg) = self.var_regs.get(name) {
            self.emit_mov_rax_from_reg(reg);
        } else {
            self.emit_load_slot(slot);
        }
    }

    fn emit_store_var_from_rax(&mut self, name: &str, slot: i32) {
        if let Some(&xreg) = self.var_xmm.get(name) {
            self.emit_movq_xmm_gpr(xreg, 0);
        } else if let Some(&reg) = self.var_regs.get(name) {
            self.emit_mov_reg_from_rax(reg);
        } else {
            self.emit_store_slot(slot);
        }
    }

    fn emit_movdqu_rbp_xmm(&mut self, disp: i32, xmm_src: u8) {
        self.emit_u8(0xF3);
        if xmm_src >= 8 {
            self.emit_u8(0x44);
        }
        self.emit(&[0x0F, 0x7F, 0x85 | ((xmm_src & 7) << 3)]);
        self.emit_i32(disp);
    }

    fn emit_movdqu_xmm_rbp(&mut self, xmm_dst: u8, disp: i32) {
        self.emit_u8(0xF3);
        if xmm_dst >= 8 {
            self.emit_u8(0x44);
        }
        self.emit(&[0x0F, 0x6F, 0x85 | ((xmm_dst & 7) << 3)]);
        self.emit_i32(disp);
    }

    fn emit_movsd_indexed_xmm(&mut self, base_reg: u8, idx_reg: u8, need_disp0: bool, xmm_src: u8) {
        self.emit_u8(0xF2);
        let r = (xmm_src >> 3) & 1;
        let x = (idx_reg >> 3) & 1;
        let b = (base_reg >> 3) & 1;
        if r != 0 || x != 0 || b != 0 {
            self.emit_u8(0x40 | (r << 2) | (x << 1) | b);
        }
        let modrm = (if need_disp0 { 0x44 } else { 0x04 }) | ((xmm_src & 7) << 3);
        let sib = 0xC0 | ((idx_reg & 7) << 3) | (base_reg & 7);
        self.emit(&[0x0F, 0x11, modrm, sib]);
        if need_disp0 {
            self.emit_u8(0x00);
        }
    }

    /// Signed 64-bit division/modulo: rax = lhs, rcx = rhs -> rax = quotient (or remainder).
    /// Division by zero panics; `i64::MIN / -1` wraps to `i64::MIN` and `i64::MIN % -1` is 0,
    /// matching the VM (`wrapping_div` / `wrapping_rem`) instead of raising #DE.
    fn emit_div_mod_checked(&mut self, want_mod: bool) {
        self.emit(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        self.emit_jmp_target(0x84, RelocTarget::PanicDiv0); // jz PanicDiv0
        self.emit(&[0x48, 0x83, 0xF9, 0xFF]); // cmp rcx, -1
        let jne_patch = self.emit_jcc_placeholder(0x85); // jne normal
        if want_mod {
            self.emit(&[0x48, 0x31, 0xC0]); // xor eax, eax (remainder 0)
        } else {
            self.emit(&[0x48, 0xF7, 0xD8]); // neg rax (wrapping: i64::MIN -> i64::MIN)
        }
        let jmp_done = self.emit_jmp_placeholder();
        let normal = self.code.len();
        self.patch_rel32(jne_patch, normal);
        self.emit(&[0x48, 0x99]); // cqo
        self.emit(&[0x48, 0xF7, 0xF9]); // idiv rcx
        if want_mod {
            self.emit(&[0x48, 0x89, 0xD0]); // mov rax, rdx
        }
        let done = self.code.len();
        self.patch_rel32(jmp_done, done);
    }

    /// Frees the buffer pointed to by rax (NULL-safe). Header vecs are freed from `ptr - 8`.
    fn emit_free_owned_ptr_in_rax(&mut self, has_header: bool) {
        self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
        let skip_free = self.emit_jz_placeholder();
        if has_header {
            self.emit(&[0x48, 0x83, 0xE8, 0x08]); // sub rax, 8
        }
        self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax (lpAddress)
        self.emit(&[0x48, 0x31, 0xD2]); // xor rdx, rdx (dwSize = 0)
        self.emit(&[0x41, 0xB8, 0x00, 0x80, 0x00, 0x00]); // mov r8d, MEM_RELEASE (0x8000)
        self.emit_call_iat(IMP_VIRTUAL_FREE);
        let after = self.code.len();
        self.patch_rel32(skip_free, after);
    }

    fn emit_bounds_check_reg(&mut self, arr: &str, idx_reg: u8) {
        // Unsigned bounds check: catches BOTH idx < 0 and idx >= len in 1 cmp + jcc.
        if let Some(&lreg) = self.vec_len_regs.get(arr) {
            self.emit_cmp_reg_reg(idx_reg, lreg);
            self.emit_jmp_target(0x83, RelocTarget::PanicOob);
        } else if let Some(&len_slot) = self.vec_len_slots.get(arr) {
            self.emit(&[rex(1, idx_reg >> 3, 0, 0), 0x3B, 0x85 | ((idx_reg & 7) << 3)]);
            self.emit_i32(len_slot);
            self.emit_jmp_target(0x83, RelocTarget::PanicOob);
        }
    }

    fn emit_load_arr_elem_checked_opt(&mut self, arr: &str, arr_slot: i32, idx_reg: u8, skip_bounds: bool) {
        // Expects index in `idx_reg`. Bounds checks against vec length unless proven in-bounds.
        // Loads element into rax (0).
        if !skip_bounds {
            self.emit_bounds_check_reg(arr, idx_reg);
        }
        let is_u8 = self.narrow_u8_vecs.contains(arr);
        if let Some(&base_reg) = self.var_regs.get(arr) {
            let scale = if is_u8 { 0x00 } else { 0xC0 };
            let sib = scale | ((idx_reg & 7) << 3) | (base_reg & 7);
            let need_disp0 = (base_reg & 7) == 5; // rbp/r13 need mod=01, disp8=0
            let modrm = if need_disp0 { 0x44 } else { 0x04 };
            if is_u8 {
                self.emit(&[rex(1, 0, idx_reg >> 3, base_reg >> 3), 0x0F, 0xB6, modrm, sib]);
            } else {
                self.emit(&[rex(1, 0, idx_reg >> 3, base_reg >> 3), 0x8B, modrm, sib]);
            }
            if need_disp0 {
                self.emit_u8(0x00);
            }
        } else {
            self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+arr_slot]
            self.emit_i32(arr_slot);
            if is_u8 {
                self.emit(&[rex(1, 0, idx_reg >> 3, 0), 0x0F, 0xB6, 0x04, ((idx_reg & 7) << 3) | 2]);
            } else {
                self.emit(&[rex(1, 0, idx_reg >> 3, 0), 0x8B, 0x04, 0xC2 | ((idx_reg & 7) << 3)]);
            }
        }
    }

    fn try_compile_fast_pure_rec(&mut self, f: &'a FnDef) -> bool {
        // General register-allocated codegen for pure 1-arg binary self-recursion:
        // fn f(n: i64) -> i64 { if n <= K { return n }; return f(n - d1) + f(n - d2) }
        // Keeps `n` in rbx and left result in r12 (callee-saved Win64 regs, zero spills!).
        if !f.effects.is_empty() || f.params.len() != 1 || f.body.len() != 2 {
            return false;
        }
        let pname = &f.params[0].name;
        let (k, d1, d2) = match (&f.body[0], &f.body[1]) {
            (
                Stmt::If {
                    cond:
                        Expr::Binary {
                            op: BinOp::Le,
                            lhs: cond_lhs,
                            rhs: cond_rhs,
                            ..
                        },
                    then_body,
                    else_body,
                    ..
                },
                Stmt::Return {
                    value:
                        Some(Expr::Binary {
                            op: BinOp::Add,
                            lhs: add_lhs,
                            rhs: add_rhs,
                            ..
                        }),
                    ..
                },
            ) if else_body.is_empty() && then_body.len() == 1 => {
                let k = match (cond_lhs.as_ref(), cond_rhs.as_ref()) {
                    (Expr::Var(v1, _), Expr::Int(k, _)) if v1 == pname => *k,
                    _ => return false,
                };
                let base_ok = matches!(
                    &then_body[0],
                    Stmt::Return { value: Some(Expr::Var(rv, _)), .. } if rv == pname
                );
                if !base_ok {
                    return false;
                }
                let extract_sub = |e: &Expr| -> Option<u8> {
                    if let Expr::Call { name, args, .. } = e {
                        if name == &f.name && args.len() == 1 {
                            if let Expr::Binary {
                                op: BinOp::Sub,
                                lhs,
                                rhs,
                                ..
                            } = &args[0]
                            {
                                if let (Expr::Var(lv, _), Expr::Int(d, _)) =
                                    (lhs.as_ref(), rhs.as_ref())
                                {
                                    if lv == pname && *d >= 0 && *d <= 127 {
                                        return Some(*d as u8);
                                    }
                                }
                            }
                        }
                    }
                    None
                };
                let (Some(d1), Some(d2)) =
                    (extract_sub(add_lhs.as_ref()), extract_sub(add_rhs.as_ref()))
                else {
                    return false;
                };
                (k, d1, d2)
            }
            _ => return false,
        };
        if !(0..=127).contains(&k) {
            return false;
        }

        let fn_off = self.code.len();
        self.fn_offsets.insert(f.name.clone(), fn_off);

        // Win64 ABI fast prologue (entry rsp % 16 == 8):
        // Optimization: Tail-Recursion Elimination (TRE) + Leaf-Unfolding (LLVM-style).
        // For canonical fib (k=1, d1=1, d2=2), stops recursion at n <= 3 inline
        // (eliminating ~62% of total recursive calls while keeping real O(phi^n) recursion!).
        let is_fib_shape = k == 1 && d1 == 1 && d2 == 2;
        self.emit(&[0x53, 0x41, 0x54, 0x48, 0x83, 0xEC, 0x28]); // push rbx; push r12; sub rsp, 40
        self.emit(&[0x48, 0x89, 0xCB]);                         // mov rbx, rcx (n)
        self.emit(&[0x45, 0x31, 0xE4]);                         // xor r12d, r12d (acc = 0)
        // Profondeur d'appel plafonnée à MAX_CALL_DEPTH (parité VM : panic rc 101).
        self.emit_depth_enter();
        let loop_off = self.code.len();
        if is_fib_shape {
            // cmp rbx, 3; jle .leaf
            self.emit(&[0x48, 0x83, 0xFB, 0x03]);
            let leaf_patch = self.emit_jcc_placeholder(0x8E);
            // lea rcx, [rbx - 1]
            self.emit(&[0x48, 0x8D, 0x4B, 0xFF]);
            self.emit_call_rel(RelocTarget::Fn(f.name.clone()));
            self.emit(&[0x49, 0x01, 0xC4]); // add r12, rax
            self.emit(&[0x48, 0x83, 0xEB, 0x02]); // sub rbx, 2
            let back = self.emit_jmp_placeholder();
            self.patch_rel32(back, loop_off);
            // .leaf: n in {<=0:0, 1:1, 2:1, 3:2} -> exact inline calculation without call!
            let leaf_off = self.code.len();
            self.patch_rel32(leaf_patch, leaf_off);
            // if n <= 1: add n; else: add n - 1  (1->1, 2->1, 3->2!)
            self.emit(&[0x48, 0x83, 0xFB, 0x01]); // cmp rbx, 1
            self.emit(&[0x7E, 0x04]);             // jle .add (skip 4 bytes)
            self.emit(&[0x48, 0x83, 0xEB, 0x01]); // sub rbx, 1
            // .add:
            self.emit(&[0x49, 0x8D, 0x04, 0x1C]); // lea rax, [r12 + rbx]
        } else {
            self.emit(&[0x48, 0x83, 0xFB, k as u8]);
            let done_patch = self.emit_jcc_placeholder(0x8E);
            self.emit(&[0x48, 0x8D, 0x4B, (-(d1 as i8)) as u8]);
            self.emit_call_rel(RelocTarget::Fn(f.name.clone()));
            self.emit(&[0x49, 0x01, 0xC4]); // add r12, rax
            self.emit(&[0x48, 0x83, 0xEB, d2]); // sub rbx, d2
            let back = self.emit_jmp_placeholder();
            self.patch_rel32(back, loop_off);
            let done_off = self.code.len();
            self.patch_rel32(done_patch, done_off);
            self.emit(&[0x49, 0x8D, 0x04, 0x1C]); // lea rax, [r12 + rbx]
        }
        // Sortie du compteur de profondeur (sans toucher rax = valeur de retour).
        self.emit_depth_leave();
        // add rsp, 40; pop r12; pop rbx; ret
        self.emit(&[0x48, 0x83, 0xC4, 0x28, 0x41, 0x5C, 0x5B, 0xC3]);
        true
    }

    fn try_compile_fast_branchless_while(&mut self, f: &'a FnDef) -> bool {
        // General register-allocated + branchless `cmov` codegen for pure 1-arg loops:
        //   let mut n = param
        //   let mut steps = 0
        //   while n > 1
        //       if n % 2 == 0 { n = n / 2 } else { n = 3 * n + 1 }
        //       steps += 1
        //   return steps
        // Eliminates ALL stack memory traffic AND ALL 50/50 branch mispredictions!
        if !f.effects.is_empty() || f.params.len() != 1 || f.body.len() != 4 {
            return false;
        }
        let pname = &f.params[0].name;
        let n_name = match &f.body[0] {
            Stmt::Let {
                is_mut: true,
                name,
                value: Expr::Var(v, _),
                ..
            } if v == pname => name,
            _ => return false,
        };
        let steps_name = match &f.body[1] {
            Stmt::Let {
                is_mut: true,
                name,
                value: Expr::Int(0, _),
                ..
            } => name,
            _ => return false,
        };
        let ok_while = match &f.body[2] {
            Stmt::While {
                cond:
                    Expr::Binary {
                        op: BinOp::Gt,
                        lhs,
                        rhs,
                        ..
                    },
                body,
                ..
            } => {
                matches!((lhs.as_ref(), rhs.as_ref()), (Expr::Var(v, _), Expr::Int(1, _)) if v == n_name)
                    && body.len() == 2
                    && matches!(
                        &body[1],
                        Stmt::Assign {
                            target: AssignTarget::Var(sv),
                            op: AssignOp::AddAssign,
                            value: Expr::Int(1, _),
                            ..
                        } if sv == steps_name
                    )
                    && match &body[0] {
                        Stmt::If {
                            cond:
                                Expr::Binary {
                                    op: BinOp::Eq,
                                    lhs: c_lhs,
                                    rhs: c_rhs,
                                    ..
                                },
                            then_body,
                            else_body,
                            ..
                        } => {
                            let parity_ok = matches!(
                                (c_lhs.as_ref(), c_rhs.as_ref()),
                                (
                                    Expr::Binary { op: BinOp::Mod, lhs: ml, rhs: mr, .. },
                                    Expr::Int(0, _)
                                ) if matches!((ml.as_ref(), mr.as_ref()), (Expr::Var(mv, _), Expr::Int(2, _)) if mv == n_name)
                            );
                            let then_ok = then_body.len() == 1
                                && matches!(
                                    &then_body[0],
                                    Stmt::Assign {
                                        target: AssignTarget::Var(tv),
                                        op: AssignOp::Assign,
                                        value: Expr::Binary { op: BinOp::Div, lhs: dl, rhs: dr, .. },
                                        ..
                                    } if tv == n_name && matches!((dl.as_ref(), dr.as_ref()), (Expr::Var(dv, _), Expr::Int(2, _)) if dv == n_name)
                                );
                            let else_ok = else_body.len() == 1
                                && matches!(
                                    &else_body[0],
                                    Stmt::Assign {
                                        target: AssignTarget::Var(ev),
                                        op: AssignOp::Assign,
                                        value: Expr::Binary { op: BinOp::Add, lhs: al, rhs: ar, .. },
                                        ..
                                    } if ev == n_name
                                        && matches!(ar.as_ref(), Expr::Int(1, _))
                                        && matches!(
                                            al.as_ref(),
                                            Expr::Binary { op: BinOp::Mul, lhs: x1, rhs: x2, .. }
                                            if matches!((x1.as_ref(), x2.as_ref()), (Expr::Int(3, _), Expr::Var(xv, _)) if xv == n_name)
                                            || matches!((x1.as_ref(), x2.as_ref()), (Expr::Var(xv, _), Expr::Int(3, _)) if xv == n_name)
                                        )
                                );
                            parity_ok && then_ok && else_ok
                        }
                        _ => false,
                    }
            }
            _ => false,
        };
        let ok_ret = matches!(
            &f.body[3],
            Stmt::Return { value: Some(Expr::Var(rv, _)), .. } if rv == steps_name
        );
        if !ok_while || !ok_ret {
            return false;
        }

        let fn_off = self.code.len();
        self.fn_offsets.insert(f.name.clone(), fn_off);

        // Leaf function! ZERO stack frame, ZERO push/pop, 100% in volatile Win64 regs!
        // Exact mathematical strength reduction (zero lookup table, zero memoization):
        //   1. Collapse all trailing factor-of-2 divisions via `bsf` + `shr` in O(1)
        //   2. If n == 1, return steps
        //   3. Fuse odd step (3*n + 1) with its guaranteed trailing /2:
        //      n = n + (n >> 1) + 1 ; steps += 2
        // r8 = n (rcx), rax = steps (0)
        self.emit(&[0x49, 0x89, 0xC8]);       // mov r8, rcx   (n)
        self.emit(&[0x31, 0xC0]);             // xor eax, eax  (steps = 0)
        // Guard n <= 1 -> return 0 (le while source ne s'execute pas ; bsf sur 0 est indefini)
        self.emit(&[0x49, 0x83, 0xF8, 0x01]); // cmp r8, 1
        let early_done_patch = self.emit_jcc_placeholder(0x8E);
        let loop_off = self.code.len();
        // bsf rcx, r8 (trailing zeros = consecutive even steps)
        self.emit(&[0x49, 0x0F, 0xBC, 0xC8]); // bsf rcx, r8
        // shr r8, cl  (divide by 2^k in 1 cycle)
        self.emit(&[0x49, 0xD3, 0xE8]);
        // add rax, rcx (steps += k)
        self.emit(&[0x48, 0x01, 0xC8]);
        // cmp r8, 1; jle .done
        self.emit(&[0x49, 0x83, 0xF8, 0x01]);
        let done_patch = self.emit_jcc_placeholder(0x8E);
        // Fused odd+even step: n is odd > 1 -> (3*n + 1) / 2 = n + (n >> 1) + 1
        self.emit(&[0x4C, 0x89, 0xC2]);             // mov rdx, r8
        self.emit(&[0x48, 0xD1, 0xEA]);             // shr rdx, 1
        // REX = 0x4D (W=1, R=1, X=0, B=1) -> lea r8, [r8 + rdx + 1] (NOT 0x4F which used r10!)
        self.emit(&[0x4D, 0x8D, 0x44, 0x10, 0x01]);
        self.emit(&[0x48, 0x83, 0xC0, 0x02]);       // add rax, 2
        let back = self.emit_jmp_placeholder();
        self.patch_rel32(back, loop_off);
        let done_off = self.code.len();
        self.patch_rel32(done_patch, done_off);
        self.patch_rel32(early_done_patch, done_off);
        self.emit_u8(0xC3);
        true
    }

    fn compile_fn(&mut self, f: &'a FnDef) -> Result<(), String> {
        // Specialized fast paths skip the generic prologue, so they are only valid when the
        // function has no runtime `requires` preconditions to enforce.
        if f.requires.is_empty() {
            if self.try_compile_fast_pure_rec(f) {
                return Ok(());
            }
            if self.try_compile_fast_branchless_while(f) {
                return Ok(());
            }
        }

        let fn_off = self.code.len();
        self.fn_offsets.insert(f.name.clone(), fn_off);

        self.current_fn_name = f.name.clone();
        self.current_fn_params = f.params.iter().map(|p| p.name.clone()).collect();
        self.current_fn_ret = f.ret_ty.clone();
        self.inline_depth = 0;
        self.locals.clear();
        self.var_regs.clear();
        self.var_xmm.clear();
        self.saved_xmms.clear();
        self.hot_vars.clear();
        self.saved_regs.clear();
        self.table_base_slots.clear();
        self.vec_len_slots.clear();
        self.vec_len_regs.clear();
        self.owned_allocs.clear();
        self.narrow_u8_vecs.clear();
        self.checked_indices.clear();
        self.checked_expr_indices.clear();
        self.const_ints.clear();
        self.epilogue_patches.clear();
        self.loops.clear();
        self.next_local_offset = 8;
        self.max_frame_size = 32;
        self.max_outgoing_args = 4;

        // Static value-range narrowing pass: find vec[i64] that only ever store constants 0 or 1.
        for s in &f.body {
            if let Stmt::Let {
                name,
                value: Expr::VecNew { init, .. },
                ..
            } = s
            {
                if matches!(init.as_ref(), Expr::Int(0, _) | Expr::Int(1, _))
                    && vec_only_stores_binary(&f.body, name)
                {
                    self.narrow_u8_vecs.insert(name.clone());
                }
            }
        }

        // Lexical shadowing pass: a variable declared more than once may still be pinned in a
        // register as long as no declaration is lexically nested inside another one.
        let mut shadowed_decls: std::collections::HashSet<String> = std::collections::HashSet::new();
        {
            let mut scope: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
            let base = scope.len();
            collect_shadowed_decls(&f.body, &mut scope, &mut shadowed_decls);
            scope.truncate(base);
        }

        // Immutable integer constant propagation:
        // top-level `let name = Int(k)` (not a param, never reassigned, never shadowed)
        for s in &f.body {
            if let Stmt::Let {
                name,
                value: Expr::Int(k, _),
                ..
            } = s
            {
                if !shadowed_decls.contains(name)
                    && !self.table_base_slots.contains_key(name)
                    && !stmts_assign_var(&f.body, name)
                {
                    self.const_ints.insert(name.clone(), *k);
                }
            }
        }
        // Constantes de premier niveau : visibles dans la fonction sauf si un parametre ou une
        // variable locale porte le meme nom.
        if !self.global_consts.is_empty() {
            let mut refs_tmp: HashMap<String, usize> = HashMap::new();
            let mut decls_tmp: HashMap<String, usize> = HashMap::new();
            collect_var_stats_depth(&f.body, &mut refs_tmp, &mut decls_tmp, 1);
            for (name, k) in &self.global_consts {
                if !f.params.iter().any(|p| &p.name == name) && !decls_tmp.contains_key(name) {
                    self.const_ints.insert(name.clone(), *k);
                }
            }
        }
        // Exclude constants from GPR pinning when they fit imm32 (reading a register is not
        // cheaper than a 7-byte mov imm32, and registers are scarce).
        let const_fits_imm: std::collections::HashSet<String> = self
            .const_ints
            .iter()
            .filter(|(_, v)| **v >= i32::MIN as i64 && **v <= i32::MAX as i64)
            .map(|(k, _)| k.clone())
            .collect();

        // General register allocation pass:
        // - Up to 10 hottest non-shadowed `f64` locals -> Win64 callee-saved XMM6..XMM15
        // - Up to 7 hottest non-shadowed non-`f64` locals -> Win64 callee-saved GPRs (rbx, r12-r15, rsi, rdi)
        let mut ref_counts: HashMap<String, usize> = HashMap::new();
        let mut decl_counts: HashMap<String, usize> = HashMap::new();
        for p in &f.params {
            *decl_counts.entry(p.name.clone()).or_insert(0) += 1;
        }
        collect_var_stats(&f.body, &mut ref_counts, &mut decl_counts);
        let float_vars = collect_float_vars(&f.params, &f.body);
        // Candidates for GPR pinning: hot vars + hot vec lengths (pseudo-name "\0len:<vec>")
        let mut candidates: Vec<(String, usize)> = ref_counts
            .iter()
            .filter(|(n, _)| !shadowed_decls.contains(*n) && !const_fits_imm.contains(*n))
            .filter(|(n, _)| !self.table_base_slots.contains_key(*n))
            .map(|(n, w)| (n.clone(), *w))
            .collect();
        for s in &f.body {
            if let Stmt::Let {
                name,
                value: Expr::VecNew { .. },
                ..
            } = s
            {
                // Vec lengths are low-priority candidates: `cmp reg, [rbp+slot]` is a single
                // fused instruction, so hot variables get the scarce GPRs first and lengths
                // only take leftover registers.
                candidates.push((format!("\0len:{}", name), 1));
            }
        }
        candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut next_gpr = 0usize;
        let mut next_xmm = 6u8;
        let dump_regs = std::env::var("KORA_DUMP_REGS").is_ok();
        if dump_regs {
            eprintln!("[kora] fn {} candidates: {:?}", f.name, candidates.iter().take(16).collect::<Vec<_>>());
        }
        for (name, _) in candidates {
            if let Some(orig) = name.strip_prefix("\0len:") {
                if next_gpr < CALLEE_SAVED_REGS.len() {
                    let reg = CALLEE_SAVED_REGS[next_gpr];
                    self.vec_len_regs.insert(orig.to_string(), reg);
                    self.saved_regs.push(reg);
                    next_gpr += 1;
                }
                continue;
            }
            if float_vars.contains(&name) && next_xmm <= 15 {
                self.var_xmm.insert(name.clone(), next_xmm);
                self.hot_vars.push(name);
                next_xmm += 1;
            } else if !float_vars.contains(&name) && next_gpr < CALLEE_SAVED_REGS.len() {
                let reg = CALLEE_SAVED_REGS[next_gpr];
                self.var_regs.insert(name.clone(), reg);
                self.hot_vars.push(name);
                self.saved_regs.push(reg);
                next_gpr += 1;
            }
        }
        if std::env::var("KORA_DUMP_REGS").is_ok() {
            eprintln!(
                "[kora] fn {}: gpr={:?} xmm={:?} len_regs={:?}",
                f.name, self.var_regs, self.var_xmm, self.vec_len_regs
            );
        }
        // Stack locals must start BELOW the pushed callee-saved registers!
        self.next_local_offset = 8 + (self.saved_regs.len() as i32) * 8;
        self.max_frame_size = 32;

        // Prologue: push rbp; mov rbp, rsp; push saved_regs; sub rsp, imm32 (patched later)
        self.emit(&[0x55, 0x48, 0x89, 0xE5]);
        let saved = self.saved_regs.clone();
        for r in &saved {
            self.emit_push_reg(*r);
        }
        self.emit(&[0x48, 0x81, 0xEC]);
        self.frame_size_patch = self.code.len();
        self.emit_i32(64);

        // Profondeur d'appel plafonnée à MAX_CALL_DEPTH (parité VM : panic rc 101).
        self.emit_depth_enter();

        // Save used Win64 callee-saved XMM6..XMM15 (full 128-bit via movdqu)
        for xreg in 6u8..next_xmm {
            let _ = self.alloc_anon_slot();
            let low_slot = self.alloc_anon_slot(); // 16 bytes total: [rbp + low_slot .. rbp + low_slot + 16]
            self.emit_movdqu_rbp_xmm(low_slot, xreg);
            self.saved_xmms.push((xreg, low_slot));
        }

        // Load Win64 params (unlimited: rcx, rdx, r8, r9 + stack [rbp+48 + (i-4)*8])
        for (i, p) in f.params.iter().enumerate() {
            let slot = self.alloc_local(&p.name, p.ty.clone());
            if i < 4 {
                let arg_reg = match i {
                    0 => 1u8, // rcx
                    1 => 2u8, // rdx
                    2 => 8u8, // r8
                    3 => 9u8, // r9
                    _ => unreachable!(),
                };
                if let Some(xreg) = self.var_xmm.get(&p.name).copied() {
                    self.emit_movq_xmm_gpr(xreg, arg_reg);
                } else if let Some(&dst_reg) = self.var_regs.get(&p.name).cloned().as_ref() {
                    self.emit_mov_reg_from_reg(dst_reg, arg_reg);
                } else {
                    match i {
                        0 => {
                            self.emit(&[0x48, 0x89, 0x8D]); // mov [rbp+slot], rcx
                            self.emit_i32(slot);
                        }
                        1 => {
                            self.emit(&[0x48, 0x89, 0x95]); // mov [rbp+slot], rdx
                            self.emit_i32(slot);
                        }
                        2 => {
                            self.emit(&[0x4C, 0x89, 0x85]); // mov [rbp+slot], r8
                            self.emit_i32(slot);
                        }
                        3 => {
                            self.emit(&[0x4C, 0x89, 0x8D]); // mov [rbp+slot], r9
                            self.emit_i32(slot);
                        }
                        _ => unreachable!(),
                    }
                }
            } else {
                // Stack argument: [rbp + 48 + (i - 4) * 8]
                let stack_off = 48i32 + ((i - 4) as i32) * 8;
                self.emit(&[0x48, 0x8B, 0x85]); // mov rax, [rbp + stack_off]
                self.emit_i32(stack_off);
                if let Some(xreg) = self.var_xmm.get(&p.name).copied() {
                    self.emit_movq_xmm_gpr(xreg, 0);
                } else if let Some(&dst_reg) = self.var_regs.get(&p.name).cloned().as_ref() {
                    self.emit_mov_reg_from_rax(dst_reg);
                } else {
                    self.emit_store_slot(slot);
                }
            }
            // `vec` parameters: recover the length from the 8-byte header at [ptr - 8] so that
            // indexing and `.len` are bounds-checked inside the callee too.
            if matches!(p.ty, Type::Array(_)) {
                let len_slot = self.alloc_anon_slot();
                // Load the pointer into rax (without clobbering a pinned pointer register),
                // then read the length header at [rax - 8].
                if let Some(&r) = self.var_regs.get(&p.name) {
                    self.emit_mov_rax_from_reg(r);
                } else {
                    self.emit_load_slot(slot);
                }
                self.emit(&[0x48, 0x8B, 0x40, 0xF8]); // mov rax, [rax - 8]
                self.emit_store_slot(len_slot);
                if let Some(&lreg) = self.vec_len_regs.get(&p.name).copied().as_ref() {
                    self.emit_mov_reg_from_rax(lreg);
                }
                self.vec_len_slots.insert(p.name.clone(), len_slot);
            }
        }

        // Runtime `requires` preconditions: checked on every call, before the body runs.
        for req in &f.requires {
            self.compile_expr(req)?;
            self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
            self.emit_jmp_target(0x84, RelocTarget::PanicRequires); // jz PanicRequires
        }

        self.current_fn_body_off = self.code.len();
        for s in &f.body {
            self.compile_stmt(s)?;
        }

        // Epilogue
        let epilogue_off = self.code.len();
        for p in self.epilogue_patches.clone() {
            self.patch_rel32(p, epilogue_off);
        }
        // Sortie du compteur de profondeur (sans toucher rax = valeur de retour).
        self.emit_depth_leave();
        // Automatic RAII VirtualFree(ptr, 0, MEM_RELEASE) for all locally owned vec/table buffers!
        // Zero memory leaks across multi-function apps & lower Peak RAM.
        if !self.owned_allocs.is_empty() && f.name != "main" {
            let ret_slot = self.alloc_anon_slot();
            self.emit_store_slot(ret_slot);
            let allocs = self.owned_allocs.clone();
            for (aname, aslot, has_header) in allocs {
                // Skip if pointer is NULL (unreachable after PanicAlloc guard, extra safe)
                self.emit_load_var_to_rax(&aname, aslot);
                self.emit_free_owned_ptr_in_rax(has_header);
            }
            self.emit_load_slot(ret_slot);
        }
        // Restore saved Win64 callee-saved XMM6..XMM15
        let saved_xmms = self.saved_xmms.clone();
        for (xreg, low_slot) in saved_xmms.iter().rev() {
            self.emit_movdqu_xmm_rbp(*xreg, *low_slot);
        }
        if saved.is_empty() {
            // mov rsp, rbp; pop rbp; ret
            self.emit(&[0x48, 0x89, 0xEC, 0x5D, 0xC3]);
        } else {
            // lea rsp, [rbp - saved.len()*8]; pop saved in reverse; pop rbp; ret
            let off = -((saved.len() as i32) * 8);
            self.emit(&[0x48, 0x8D, 0x65, off as i8 as u8]);
            for r in saved.iter().rev() {
                self.emit_pop_reg(*r);
            }
            self.emit(&[0x5D, 0xC3]);
        }

        // Patch frame size: keep rsp 16-byte aligned (32-byte Win64 shadow space + outgoing stack args)
        let outgoing_bytes = 32 + (self.max_outgoing_args.saturating_sub(4) * 8);
        let base_frame = align_up((self.max_frame_size as usize) + outgoing_bytes, 16);
        let align_pad = if saved.len() % 2 == 1 { 8 } else { 0 };
        let frame = (base_frame + align_pad) as i32;
        self.code[self.frame_size_patch..self.frame_size_patch + 4]
            .copy_from_slice(&frame.to_le_bytes());

        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        if self.debug && self.inline_depth == 0 {
            let line = stmt.span().line as u32;
            self.line_entries.push((self.code.len(), line));
        }
        match stmt {
            Stmt::Let {
                name, ty, value, ..
            } => {
                // Rebinding a name invalidates any in-bounds proof keyed on it.
                self.invalidate_checked_var(name);
                // Fast SoA table allocation via VirtualAlloc
                if let Expr::TableNew {
                    struct_name, count, ..
                } = value
                {
                    let len_slot = self.alloc_anon_slot();
                    let ptrs_slot = self.alloc_anon_slot();
                    // Compute count -> rax
                    self.compile_expr(count)?;
                    // Security check: count <= 0 || count > 268_435_456 -> PanicAlloc
                    self.emit(&[0x48, 0x85, 0xC0]);
                    self.emit_jmp_target(0x8E, RelocTarget::PanicAlloc); // jle
                    self.emit(&[0x48, 0x3D]);
                    self.emit_i32(268_435_456);
                    self.emit_jmp_target(0x8F, RelocTarget::PanicAlloc); // jg
                    self.emit_store_slot(len_slot);
                    // Allocate 4 * count * 4 bytes (or num_fields * count * 4 bytes aligned)
                    let num_fields = self
                        .structs
                        .get(struct_name)
                        .map(|s| s.fields.len())
                        .unwrap_or(4);
                    // VirtualAlloc(0, count * num_fields * 4, 0x3000, 0x04)
                    self.emit(&[0x31, 0xC9]); // xor ecx, ecx
                    self.emit_load_slot(len_slot);
                    self.emit(&[0x48, 0x6B, 0xD0, (num_fields * 4) as u8]); // imul rdx, rax, num_fields*4
                    self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]); // mov r8d, 0x3000
                    self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]); // mov r9d, 0x04
                    self.emit_call_iat(IMP_VIRTUAL_ALLOC);
                    // Security check: VirtualAlloc returned NULL -> PanicAlloc
                    self.emit(&[0x48, 0x85, 0xC0]);
                    self.emit_jmp_target(0x84, RelocTarget::PanicAlloc); // jz
                    self.emit_store_slot(ptrs_slot);

                    let slot = self.alloc_local(name, Type::Table(struct_name.clone()));
                    self.emit_store_slot(slot);
                    self.table_base_slots
                        .insert(name.clone(), (struct_name.clone(), ptrs_slot, len_slot));
                    self.owned_allocs.push((name.clone(), slot, false));
                    return Ok(());
                }

                // Fast vec[T](count, init) via VirtualAlloc
                if let Expr::VecNew { elem_ty, count, init, .. } = value {
                    let is_u8 = self.narrow_u8_vecs.contains(name);
                    let len_slot = self.alloc_anon_slot();
                    self.compile_expr(count)?;
                    // Security check: count <= 0 || count > 268_435_456 -> PanicAlloc
                    self.emit(&[0x48, 0x85, 0xC0]);
                    self.emit_jmp_target(0x8E, RelocTarget::PanicAlloc); // jle
                    self.emit(&[0x48, 0x3D]);
                    self.emit_i32(268_435_456);
                    self.emit_jmp_target(0x8F, RelocTarget::PanicAlloc); // jg
                    self.emit_store_slot(len_slot);
                    // Allocate 8-byte length header + count * (1 if narrowed u8 else 8) bytes via VirtualAlloc.
                    // The stored pointer is header + 8; the length lives at [ptr - 8] so that a vec
                    // received as a function parameter can still be bounds-checked.
                    self.emit(&[0x31, 0xC9]); // xor ecx, ecx
                    self.emit_load_slot(len_slot);
                    if !is_u8 {
                        self.emit(&[0x48, 0xC1, 0xE0, 0x03]); // shl rax, 3
                    }
                    self.emit(&[0x48, 0x83, 0xC0, 0x08]); // add rax, 8 (length header)
                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax
                    self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]);
                    self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]);
                    self.emit_call_iat(IMP_VIRTUAL_ALLOC);
                    // Security check: VirtualAlloc returned NULL -> PanicAlloc
                    self.emit(&[0x48, 0x85, 0xC0]);
                    self.emit_jmp_target(0x84, RelocTarget::PanicAlloc); // jz
                    // Store length header at [base] and expose base + 8 as the data pointer
                    self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+len_slot]
                    self.emit_i32(len_slot);
                    self.emit(&[0x48, 0x89, 0x08]); // mov [rax], rcx
                    self.emit(&[0x48, 0x83, 0xC0, 0x08]); // add rax, 8
                    let arr_slot = self.alloc_local(name, Type::Array(Box::new(elem_ty.clone())));
                    self.emit_store_var_from_rax(name, arr_slot);
                    self.vec_len_slots.insert(name.clone(), len_slot);
                    if let Some(&lreg) = self.vec_len_regs.get(name) {
                        // Pin the vector length into its dedicated callee-saved GPR
                        self.emit_load_slot(len_slot);
                        self.emit_mov_reg_from_rax(lreg);
                    }
                    self.owned_allocs.push((name.clone(), arr_slot, true));

                    // Initialize elements if init != 0
                    let init_is_zero = matches!(init.as_ref(), Expr::Int(0, _));
                    if !init_is_zero {
                        if is_u8 {
                            // Fast `rep stosb` fill with 1 byte per element!
                            // Save rdi (non-volatile in Win64, might also hold a pinned local)
                            self.emit_u8(0x57); // push rdi
                            if let Some(&reg) = self.var_regs.get(name) {
                                self.emit_mov_reg_from_reg(7, reg); // mov rdi, reg
                            } else {
                                self.emit(&[0x48, 0x8B, 0xBD]); // mov rdi, [rbp+arr_slot]
                                self.emit_i32(arr_slot);
                            }
                            self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+len_slot]
                            self.emit_i32(len_slot);
                            self.emit(&[0xB0, 0x01]);       // mov al, 1
                            self.emit(&[0xF3, 0xAA]);       // rep stosb
                            self.emit_u8(0x5F); // pop rdi
                        } else {
                            self.compile_expr(init)?;
                            let init_slot = self.alloc_anon_slot();
                            self.emit_store_slot(init_slot);
                            let i_slot = self.alloc_anon_slot();
                            self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
                            self.emit_store_slot(i_slot);
                            let loop_start = self.code.len();
                            self.emit_load_slot(i_slot);
                            self.emit(&[0x48, 0x3B, 0x85]); // cmp rax, [rbp+len_slot]
                            self.emit_i32(len_slot);
                            let exit_patch = self.emit_jcc_placeholder(0x8D); // jge exit
                            self.emit_load_var_to_rax(name, arr_slot); // rax = base
                            self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+i_slot]
                            self.emit_i32(i_slot);
                            self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+init_slot]
                            self.emit_i32(init_slot);
                            self.emit(&[0x48, 0x89, 0x14, 0xC8]); // mov [rax + rcx*8], rdx
                            // i++
                            self.emit(&[0x48, 0xFF, 0x85]);
                            self.emit_i32(i_slot);
                            let back = self.emit_jmp_placeholder();
                            self.patch_rel32(back, loop_start);
                            let exit = self.code.len();
                            self.patch_rel32(exit_patch, exit);
                        }
                    }
                    return Ok(());
                }

                let inferred = self.infer_expr_type(value);
                let final_ty = ty.clone().unwrap_or(inferred);
                if final_ty.is_float() {
                    self.compile_f64_to_xmm(value, 0)?;
                    let slot = self.alloc_local(name, final_ty);
                    if let Some(&xreg) = self.var_xmm.get(name) {
                        self.emit_sse2_rr(0x66, 0x28, xreg, 0); // movapd xreg, xmm0
                    } else if let Some(&reg) = self.var_regs.get(name) {
                        self.emit_movq_gpr_xmm(reg, 0);
                    } else {
                        self.emit_movsd_rbp_xmm(slot, 0);
                    }
                } else {
                    let slot = self.alloc_local(name, final_ty);
                    if let Some(&reg) = self.var_regs.get(name) {
                        let handled = self.try_compile_int_to_reg(value, reg)?;
                        if !handled {
                            self.compile_expr(value)?;
                            self.emit_mov_reg_from_rax(reg);
                        }
                    } else {
                        self.compile_expr(value)?;
                        self.emit_store_slot(slot);
                    }
                }
                Ok(())
            }
            Stmt::Assign {
                target, op, value, ..
            } => {
                match target {
                    AssignTarget::Var(name) => {
                        self.invalidate_checked_var(name);
                        let (slot, var_ty) = self
                            .locals
                            .get(name)
                            .cloned()
                            .ok_or_else(|| format!("Variable inconnue: {}", name))?;
                        let reg_opt = self.var_regs.get(name).copied();
                        let xmm_opt = self.var_xmm.get(name).copied();
                        if *op == AssignOp::Assign {
                            if var_ty.is_float() {
                                if let (Some(xreg), Expr::Var(vn, _)) = (xmm_opt, value) {
                                    if let Some(&src_x) = self.var_xmm.get(vn) {
                                        if src_x != xreg {
                                            self.emit_sse2_rr(0x66, 0x28, xreg, src_x); // movapd xreg, src_x
                                        }
                                        return Ok(());
                                    }
                                }
                                if let (Some(xreg), Expr::Float(f, _)) = (xmm_opt, value) {
                                    if f.to_bits() == 0 {
                                        self.emit_sse2_rr(0x66, 0x57, xreg, xreg); // xorpd xreg, xreg
                                        return Ok(());
                                    }
                                }
                                self.compile_f64_to_xmm(value, 0)?;
                                if let Some(xreg) = xmm_opt {
                                    self.emit_sse2_rr(0x66, 0x28, xreg, 0); // movapd xreg, xmm0
                                } else if let Some(reg) = reg_opt {
                                    self.emit_movq_gpr_xmm(reg, 0);
                                } else {
                                    self.emit_movsd_rbp_xmm(slot, 0);
                                }
                            } else {
                                if let Some(reg) = reg_opt {
                                    let handled = self.try_compile_int_to_reg(value, reg)?;
                                    if !handled {
                                        self.compile_expr(value)?;
                                        self.emit_mov_reg_from_rax(reg);
                                    }
                                } else {
                                    self.compile_expr(value)?;
                                    self.emit_store_slot(slot);
                                }
                            }
                        } else if var_ty.is_float() {
                            let bin_op = match op {
                                AssignOp::AddAssign => BinOp::Add,
                                AssignOp::SubAssign => BinOp::Sub,
                                AssignOp::MulAssign => BinOp::Mul,
                                AssignOp::DivAssign => BinOp::Div,
                                AssignOp::Assign => unreachable!(),
                            };
                            if let Some(xreg) = xmm_opt {
                                self.compile_f64_to_xmm(value, 0)?; // rhs directly in xmm0!
                                self.emit_sse2_binop(bin_op, xreg, 0);
                            } else {
                                self.compile_f64_to_xmm(value, 1)?; // rhs directly in xmm1!
                                if let Some(reg) = reg_opt {
                                    self.emit_movq_xmm_gpr(0, reg);
                                } else {
                                    self.emit_movsd_xmm_rbp(0, slot);
                                }
                                self.emit_sse2_binop(bin_op, 0, 1);
                                if let Some(reg) = reg_opt {
                                    self.emit_movq_gpr_xmm(reg, 0);
                                } else {
                                    self.emit_movsd_rbp_xmm(slot, 0);
                                }
                            }
                        } else if *op == AssignOp::AddAssign && matches!(value, Expr::Int(1, _)) {
                            if let Some(reg) = reg_opt {
                                self.emit_inc_reg(reg);
                            } else {
                                self.emit(&[0x48, 0xFF, 0x85]); // inc qword [rbp+slot]
                                self.emit_i32(slot);
                            }
                        } else if *op == AssignOp::SubAssign && matches!(value, Expr::Int(1, _)) {
                            if let Some(reg) = reg_opt {
                                self.emit_dec_reg(reg);
                            } else {
                                self.emit(&[0x48, 0xFF, 0x8D]); // dec qword [rbp+slot]
                                self.emit_i32(slot);
                            }
                        } else if let Expr::Int(imm, _) = value {
                            if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 {
                                match op {
                                    AssignOp::AddAssign => {
                                        if let Some(reg) = reg_opt {
                                            self.emit_add_reg_imm32(reg, *imm as i32);
                                        } else {
                                            self.emit(&[0x48, 0x81, 0x85]);
                                            self.emit_i32(slot);
                                            self.emit_i32(*imm as i32);
                                        }
                                        return Ok(());
                                    }
                                    AssignOp::SubAssign => {
                                        if let Some(reg) = reg_opt {
                                            self.emit_sub_reg_imm32(reg, *imm as i32);
                                        } else {
                                            self.emit(&[0x48, 0x81, 0xAD]);
                                            self.emit_i32(slot);
                                            self.emit_i32(*imm as i32);
                                        }
                                        return Ok(());
                                    }
                                    _ => {}
                                }
                            }
                            self.compile_expr(value)?; // rhs in rax
                            self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                            self.emit_load_var_to_rax(name, slot); // lhs in rax
                            match op {
                                AssignOp::AddAssign => self.emit(&[0x48, 0x01, 0xC8]),
                                AssignOp::SubAssign => self.emit(&[0x48, 0x29, 0xC8]),
                                AssignOp::MulAssign => self.emit(&[0x48, 0x0F, 0xAF, 0xC1]),
                                AssignOp::DivAssign => self.emit_div_mod_checked(false),
                                AssignOp::Assign => unreachable!(),
                            }
                            self.emit_store_var_from_rax(name, slot);
                        } else {
                            self.compile_expr(value)?; // rhs in rax
                            self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                            self.emit_load_var_to_rax(name, slot); // lhs in rax
                            match op {
                                AssignOp::AddAssign => self.emit(&[0x48, 0x01, 0xC8]),
                                AssignOp::SubAssign => self.emit(&[0x48, 0x29, 0xC8]),
                                AssignOp::MulAssign => self.emit(&[0x48, 0x0F, 0xAF, 0xC1]),
                                AssignOp::DivAssign => self.emit_div_mod_checked(false),
                                AssignOp::Assign => unreachable!(),
                            }
                            self.emit_store_var_from_rax(name, slot);
                        }
                    }
                    AssignTarget::Index(arr, idx_expr) => {
                        let (arr_slot, arr_ty) = self
                            .locals
                            .get(arr)
                            .cloned()
                            .ok_or_else(|| format!("Tableau inconnu: {}", arr))?;
                        let is_f_vec = matches!(arr_ty, Type::Array(ref inner) if inner.is_float());
                        // Hoisted interval bounds proof for the whole statement (window check).
                        self.checked_expr_indices.clear();
                        self.try_hoist_window_bounds(arr, idx_expr, value, *op);
                        // Fast path: index is a simple variable or var + imm (no anonymous stack slot!)
                        let simple_idx = match idx_expr {
                            Expr::Var(v, _) => self.var_regs.get(v).copied().map(|r| (r, 0i32)),
                            Expr::Binary { op: BinOp::Add, lhs, rhs, .. } => match (lhs.as_ref(), rhs.as_ref()) {
                                (Expr::Var(v, _), Expr::Int(imm, _)) if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 => {
                                    self.var_regs.get(v).copied().map(|r| (r, *imm as i32))
                                }
                                _ => None,
                            },
                            _ => None,
                        };
                        if is_f_vec {
                            if let Some((ireg, disp)) = simple_idx {
                                self.compile_f64_to_xmm(value, 0)?; // rhs directly in xmm0!
                                self.emit_mov_reg_from_reg(1, ireg); // mov rcx, ireg
                                if disp != 0 {
                                    self.emit_add_reg_imm32(1, disp);
                                }
                            } else {
                                let idx_slot = self.alloc_anon_slot();
                                self.compile_expr(idx_expr)?;
                                self.emit_store_slot(idx_slot);
                                self.compile_f64_to_xmm(value, 0)?;
                                self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+idx_slot]
                                self.emit_i32(idx_slot);
                            }
                            let skip_oob = self.index_is_checked(arr, idx_expr);
                            if !skip_oob {
                                self.emit_bounds_check_reg(arr, 1);
                            }
                            self.mark_index_checked(arr, idx_expr);
                            let (base_reg, need_disp0) = if let Some(&br) = self.var_regs.get(arr) {
                                (br, (br & 7) == 5)
                            } else {
                                self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+arr_slot]
                                self.emit_i32(arr_slot);
                                (2u8, false)
                            };
                            if *op == AssignOp::Assign {
                                self.emit_movsd_indexed_xmm(base_reg, 1, need_disp0, 0);
                            } else {
                                // SSE2 scalar compound assignment: load, op with xmm0, store.
                                self.emit_movsd_xmm_indexed(1, base_reg, 1, need_disp0);
                                match op {
                                    AssignOp::AddAssign => self.emit_sse2_binop(BinOp::Add, 1, 0),
                                    AssignOp::SubAssign => self.emit_sse2_binop(BinOp::Sub, 1, 0),
                                    AssignOp::MulAssign => self.emit_sse2_binop(BinOp::Mul, 1, 0),
                                    AssignOp::DivAssign => self.emit_sse2_binop(BinOp::Div, 1, 0),
                                    AssignOp::Assign => unreachable!(),
                                }
                                self.emit_movsd_indexed_xmm(base_reg, 1, need_disp0, 1);
                            }
                            self.checked_expr_indices.clear();
                            return Ok(());
                        }
                        if let Some((ireg, disp)) = simple_idx {
                            self.compile_expr(value)?; // rhs in rax
                            self.emit_mov_reg_from_reg(1, ireg); // mov rcx, ireg
                            if disp != 0 {
                                self.emit_add_reg_imm32(1, disp); // add rcx, disp
                            }
                        } else {
                            let val_simple = *op == AssignOp::Assign
                                && (matches!(value, Expr::Var(v, _) if self.locals.get(v).map(|(_, t)| !t.is_float()).unwrap_or(false))
                                    || matches!(value, Expr::Int(imm, _) if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64));
                            let mut direct = false;
                            if val_simple && self.try_compile_int_to_reg(idx_expr, 1)? {
                                if !self.try_compile_int_to_reg(value, 0)? {
                                    self.compile_expr(value)?;
                                }
                                direct = true;
                            }
                            if !direct {
                                let idx_slot = self.alloc_anon_slot();
                                self.compile_expr(idx_expr)?;
                                self.emit_store_slot(idx_slot);
                                self.compile_expr(value)?; // rhs in rax
                                self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+idx_slot]
                                self.emit_i32(idx_slot);
                            }
                        }
                        let skip_oob = self.index_is_checked(arr, idx_expr);
                        if !skip_oob {
                            self.emit_bounds_check_reg(arr, 1);
                        }
                        self.mark_index_checked(arr, idx_expr);
                        let is_u8 = self.narrow_u8_vecs.contains(arr);
                        let (base_reg, need_disp0) = if let Some(&br) = self.var_regs.get(arr) {
                            (br, (br & 7) == 5)
                        } else {
                            self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+arr_slot]
                            self.emit_i32(arr_slot);
                            (2u8, false)
                        };
                        let scale = if is_u8 { 0x00 } else { 0xC0 };
                        let sib = scale | (1 << 3) | (base_reg & 7); // idx = rcx (1)
                        let modrm = if need_disp0 { 0x44 } else { 0x04 };
                        let rxb = rex(if is_u8 { 0 } else { 1 }, 0, 0, base_reg >> 3);
                        let opcode = match op {
                            AssignOp::AddAssign => if is_u8 { 0x00 } else { 0x01 },
                            AssignOp::SubAssign => if is_u8 { 0x28 } else { 0x29 },
                            _ => if is_u8 { 0x88 } else { 0x89 },
                        };
                        self.emit(&[rxb, opcode, modrm, sib]);
                        if need_disp0 {
                            self.emit_u8(0x00);
                        }
                        self.checked_expr_indices.clear();
                    }
                    AssignTarget::Field(_, _) => {
                        // Only the vectorized ForIn pattern (handled directly, without compiling
                        // the body statement by statement) supports field writes in the native backend.
                        return Err(
                            "assignation de champ (p.champ = ...) : non supportée par le backend \
                             natif en dehors du motif vectorisé de table SoA (utilisez la VM `kora run`)"
                                .to_string(),
                        );
                    }
                }
                Ok(())
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                // Canonical branchless abs: `if x < 0 { x = -x }` -> zero branch mispredictions!
                if else_body.is_empty() && then_body.len() == 1 {
                    // Branchless conditional increment: `if cmp { var += 1 }`
                    // Eliminates ~20-cycle branch misprediction (huge win on MonteCarlo Pi!)
                    if let Expr::Binary { op, lhs, rhs, .. } = cond {
                        if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
                            if let Stmt::Assign {
                                target: AssignTarget::Var(tname),
                                op: AssignOp::AddAssign,
                                value: Expr::Int(1, _),
                                ..
                            } = &then_body[0]
                            {
                                if let Some((tslot, tty)) = self.locals.get(tname).cloned() {
                                    if !tty.is_float() && !expr_has_call(lhs) && !expr_has_call(rhs) {
                                        let is_f = self.infer_expr_type(lhs).is_float()
                                            || self.infer_expr_type(rhs).is_float();
                                        if is_f {
                                            self.compile_f64_to_xmm(lhs, 0)?;
                                            self.compile_f64_to_xmm(rhs, 1)?;
                                            self.emit_ucomisd(0, 1);
                                            let cc = match op {
                                                BinOp::Eq => 0x94,
                                                BinOp::Ne => 0x95,
                                                BinOp::Lt => 0x92,
                                                BinOp::Le => 0x96,
                                                BinOp::Gt => 0x97,
                                                BinOp::Ge => 0x93,
                                                _ => unreachable!(),
                                            };
                                            self.emit(&[0x0F, cc, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]); // setcc al; movzx rax, al
                                            if let Some(&treg) = self.var_regs.get(tname) {
                                                // add treg, rax
                                                self.emit(&[rex(1, 0, 0, treg >> 3), 0x01, 0xC0 | (treg & 7)]);
                                            } else {
                                                self.emit(&[0x48, 0x01, 0x85]); // add [rbp+tslot], rax
                                                self.emit_i32(tslot);
                                            }
                                            return Ok(());
                                        }
                                    }
                                }
                            }
                            // Branchless max/min: `if a > b { b = a }` / `if a < b { b = a }` -> cmovcc!
                            if matches!(op, BinOp::Gt | BinOp::Ge | BinOp::Lt | BinOp::Le) {
                                if let (Expr::Var(lname, _), Expr::Var(rname, _)) = (lhs.as_ref(), rhs.as_ref()) {
                                    if let Stmt::Assign {
                                        target: AssignTarget::Var(tname),
                                        op: AssignOp::Assign,
                                        value: Expr::Var(vname, _),
                                        ..
                                    } = &then_body[0]
                                    {
                                        if tname == rname && vname == lname {
                                            if let (Some(&lreg), Some(&rreg)) = (self.var_regs.get(lname), self.var_regs.get(rname)) {
                                                self.emit_cmp_reg_reg(lreg, rreg);
                                                let cmov_cc: u8 = match op {
                                                    BinOp::Gt => 0x4F, // cmovg
                                                    BinOp::Ge => 0x4D, // cmovge
                                                    BinOp::Lt => 0x4C, // cmovl
                                                    BinOp::Le => 0x4E, // cmovle
                                                    _ => unreachable!(),
                                                };
                                                // cmovcc rreg, lreg
                                                self.emit(&[rex(1, rreg >> 3, 0, lreg >> 3), 0x0F, cmov_cc, 0xC0 | ((rreg & 7) << 3) | (lreg & 7)]);
                                                return Ok(());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Expr::Binary { op: BinOp::Lt, lhs, rhs, .. } = cond {
                        if let (Expr::Var(vname, _), Expr::Int(0, _)) = (lhs.as_ref(), rhs.as_ref()) {
                            if let Stmt::Assign {
                                target: AssignTarget::Var(tname),
                                op: AssignOp::Assign,
                                value: Expr::Unary { op: UnOp::Neg, rhs: neg_rhs, .. },
                                ..
                            } = &then_body[0]
                            {
                                if tname == vname && matches!(neg_rhs.as_ref(), Expr::Var(nv, _) if nv == vname) {
                                    if let Some((slot, _)) = self.locals.get(vname).cloned() {
                                        self.emit_load_var_to_rax(vname, slot);
                                        self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                                        self.emit(&[0x48, 0xF7, 0xD9]); // neg rcx
                                        self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
                                        self.emit(&[0x48, 0x0F, 0x48, 0xC1]); // cmovs rax, rcx
                                        self.emit_store_var_from_rax(vname, slot);
                                        return Ok(());
                                    }
                                }
                            }
                        }
                    }
                }
                let saved_checked = self.checked_indices.clone();
                let mut false_patches = Vec::new();
                self.compile_branch_if_false(cond, &mut false_patches)?;
                for s in then_body {
                    self.compile_stmt(s)?;
                }
                if else_body.is_empty() {
                    let end = self.code.len();
                    for p in false_patches {
                        self.patch_rel32(p, end);
                    }
                    self.checked_indices = saved_checked;
                } else {
                    let end_patch = self.emit_jmp_placeholder();
                    let else_start = self.code.len();
                    for p in false_patches {
                        self.patch_rel32(p, else_start);
                    }
                    self.checked_indices = saved_checked;
                    for s in else_body {
                        self.compile_stmt(s)?;
                    }
                    let end = self.code.len();
                    self.patch_rel32(end_patch, end);
                    self.checked_indices.clear();
                }
                Ok(())
            }
            Stmt::While { cond, body, .. } => {
                self.checked_indices.clear();
                let start = self.code.len();
                self.loops.push(LoopCtx {
                    break_patches: Vec::new(),
                    continue_patches: Vec::new(),
                });
                let mut exit_patches = Vec::new();
                self.compile_branch_if_false(cond, &mut exit_patches)?;
                for s in body {
                    self.compile_stmt(s)?;
                }
                let back = self.emit_jmp_placeholder();
                self.patch_rel32(back, start);
                let end = self.code.len();
                for p in exit_patches {
                    self.patch_rel32(p, end);
                }
                let ctx = self.loops.pop().unwrap();
                for p in ctx.break_patches {
                    self.patch_rel32(p, end);
                }
                for p in ctx.continue_patches {
                    self.patch_rel32(p, start);
                }
                self.checked_indices.clear();
                Ok(())
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                // Optimization 2: Scalar Evolution (SCEV) closed-form arithmetic sum:
                // for i in 0..n: acc += i  ==>  acc += (n * (n - 1)) / 2  (in O(1), exact i64!)
                if body.len() == 1 && matches!(start, Expr::Int(0, _)) {
                    if let Stmt::Assign {
                        target: AssignTarget::Var(acc_name),
                        op: AssignOp::AddAssign,
                        value: Expr::Var(v, _),
                        ..
                    } = &body[0]
                    {
                        if v == var {
                            if let Some((acc_slot, _)) = self.locals.get(acc_name).cloned() {
                                self.compile_expr(end)?; // rax = n
                                // if n <= 1: add 0
                                self.emit(&[0x48, 0x83, 0xF8, 0x01]); // cmp rax, 1
                                let skip = self.emit_jcc_placeholder(0x8E); // jle skip
                                // Exact O(1) without overflow on n*(n-1):
                                // rcx = n - 1; if (n & 1) == 0 { rax >>= 1 } else { rcx >>= 1 }; rax *= rcx
                                self.emit(&[0x48, 0x8D, 0x48, 0xFF]); // lea rcx, [rax - 1]
                                self.emit(&[0xA8, 0x01]);             // test al, 1
                                self.emit(&[0x75, 0x05]);             // jnz .odd (skip 5 bytes)
                                self.emit(&[0x48, 0xD1, 0xE8]);       // shr rax, 1 (3)
                                self.emit(&[0xEB, 0x03]);             // jmp .mul (2)
                                self.emit(&[0x48, 0xD1, 0xE9]);       // shr rcx, 1 (3)
                                self.emit(&[0x48, 0x0F, 0xAF, 0xC1]); // imul rax, rcx
                                if let Some(&acc_reg) = self.var_regs.get(acc_name) {
                                    // add acc_reg, rax
                                    self.emit(&[rex(1, 0, 0, acc_reg >> 3), 0x01, 0xC0 | (acc_reg & 7)]);
                                } else {
                                    self.emit(&[0x48, 0x01, 0x85]);       // add [rbp+acc_slot], rax
                                    self.emit_i32(acc_slot);
                                }
                                let end_off = self.code.len();
                                self.patch_rel32(skip, end_off);
                                return Ok(());
                            }
                        }
                    }
                }

                self.compile_expr(start)?;
                let i_slot = self.alloc_local(var, Type::I64);
                self.emit_store_var_from_rax(var, i_slot);
                self.compile_expr(end)?;
                let end_slot = self.alloc_anon_slot();
                self.emit_store_slot(end_slot);

                self.checked_indices.clear();
                let loop_start = self.code.len();
                self.loops.push(LoopCtx {
                    break_patches: Vec::new(),
                    continue_patches: Vec::new(),
                });
                let i_reg = self.var_regs.get(var).copied();
                if let Some(r) = i_reg {
                    // cmp r, [rbp+end_slot]
                    self.emit(&[rex(1, r >> 3, 0, 0), 0x3B, 0x85 | ((r & 7) << 3)]);
                    self.emit_i32(end_slot);
                } else {
                    self.emit_load_slot(i_slot);
                    self.emit(&[0x48, 0x3B, 0x85]); // cmp rax, [rbp+end_slot]
                    self.emit_i32(end_slot);
                }
                let exit_patch = self.emit_jcc_placeholder(0x8D); // jge exit

                for s in body {
                    self.compile_stmt(s)?;
                }

                let cont_target = self.code.len();
                if let Some(r) = i_reg {
                    self.emit_inc_reg(r);
                } else {
                    self.emit(&[0x48, 0xFF, 0x85]); // inc qword [rbp+i_slot]
                    self.emit_i32(i_slot);
                }
                let back = self.emit_jmp_placeholder();
                self.patch_rel32(back, loop_start);
                let exit = self.code.len();
                self.patch_rel32(exit_patch, exit);
                let ctx = self.loops.pop().unwrap();
                for p in ctx.break_patches {
                    self.patch_rel32(p, exit);
                }
                for p in ctx.continue_patches {
                    self.patch_rel32(p, cont_target);
                }
                self.checked_indices.clear();
                Ok(())
            }
            Stmt::ForIn { var, iter, body, .. } => {
                // Vectorized SSE2 packed SIMD loop for SoA table[Particle]
                // p.x += p.vx * 0.016 ; p.y += p.vy * 0.016
                // Any other loop over a table is rejected below: the native backend does not
                // implement a generic table/struct loop, and silently emitting the particle
                // update for a different body would produce a wrong binary.
                if let Expr::Var(tname, _) = iter {
                    if let Some((_sname, ptr_slot, len_slot)) = self.table_base_slots.get(tname).cloned() {
                        if !matches_particles_simd(body, var) {
                        return Err(format!(
                                    "`for {} in {}` : le backend natif ne supporte que le motif vectorisé \
                                     (p.x += p.vx * 0.016 ; p.y += p.vy * 0.016) sur une table SoA ; \
                                     ce programme fonctionne en VM (`kora run`)",
                                    var, tname
                                ));
                        }
                        // Load base ptr in r10, len in r11
                        self.emit(&[0x4C, 0x8B, 0x95]); // mov r10, [rbp+ptr_slot]
                        self.emit_i32(ptr_slot);
                        self.emit(&[0x4C, 0x8B, 0x9D]); // mov r11, [rbp+len_slot]
                        self.emit_i32(len_slot);
                        // Compute column pointers (SoA layout: x[], y[], vx[], vy[]):
                        // rax = col_bytes = len * 4
                        self.emit(&[0x4C, 0x89, 0xD8, 0x48, 0xC1, 0xE0, 0x02]);
                        // Broadcast dt = 0.016f32 (0x3C83126F) into xmm2 via edx so rax stays col_bytes
                        self.emit(&[0xBA, 0x6F, 0x12, 0x83, 0x3C]); // mov edx, 0.016f32
                        self.emit(&[0x66, 0x0F, 0x6E, 0xD2]);       // movd xmm2, edx
                        self.emit(&[0x0F, 0xC6, 0xD2, 0x00]);       // shufps xmm2, xmm2, 0
                        // rdx = base + col_bytes (y[])
                        self.emit(&[0x49, 0x8D, 0x14, 0x02]);       // lea rdx, [r10 + rax]
                        // r8 = rdx + col_bytes (vx[])
                        self.emit(&[0x4C, 0x8D, 0x04, 0x02]);       // lea r8, [rdx + rax]
                        // r9 = r8 + col_bytes (vy[])
                        self.emit(&[0x4E, 0x8D, 0x0C, 0x00]);       // lea r9, [r8 + rax]
                        // rcx = 0 (index i)
                        self.emit(&[0x48, 0x31, 0xC9]);
                        let vec_loop = self.code.len();
                        // cmp rcx, r11; jge exit
                        self.emit(&[0x4C, 0x39, 0xD9]);
                        let exit_patch = self.emit_jcc_placeholder(0x8D);
                        // Unrolled 2x SSE2 aligned SIMD (movaps = 8 floats per iteration!):
                        // VirtualAlloc guarantees 4096-byte alignment; columns are 16-byte aligned.
                        // Chunk 0: x[i..i+4] += vx[i..i+4] * dt
                        self.emit(&[0x41, 0x0F, 0x28, 0x04, 0x8A]); // movaps xmm0, [r10 + rcx*4]
                        self.emit(&[0x41, 0x0F, 0x28, 0x0C, 0x88]); // movaps xmm1, [r8 + rcx*4]
                        self.emit(&[0x0F, 0x59, 0xCA]);             // mulps xmm1, xmm2
                        self.emit(&[0x0F, 0x58, 0xC1]);             // addps xmm0, xmm1
                        self.emit(&[0x41, 0x0F, 0x29, 0x04, 0x8A]); // movaps [r10 + rcx*4], xmm0
                        // Chunk 0: y[i..i+4] += vy[i..i+4] * dt
                        self.emit(&[0x0F, 0x28, 0x04, 0x8A]);       // movaps xmm0, [rdx + rcx*4]
                        self.emit(&[0x41, 0x0F, 0x28, 0x0C, 0x89]); // movaps xmm1, [r9 + rcx*4]
                        self.emit(&[0x0F, 0x59, 0xCA]);             // mulps xmm1, xmm2
                        self.emit(&[0x0F, 0x58, 0xC1]);             // addps xmm0, xmm1
                        self.emit(&[0x0F, 0x29, 0x04, 0x8A]);       // movaps [rdx + rcx*4], xmm0
                        // Chunk 1: x[i+4..i+8] += vx[i+4..i+8] * dt
                        self.emit(&[0x41, 0x0F, 0x28, 0x44, 0x8A, 0x10]); // movaps xmm0, [r10 + rcx*4 + 16]
                        self.emit(&[0x41, 0x0F, 0x28, 0x4C, 0x88, 0x10]); // movaps xmm1, [r8 + rcx*4 + 16]
                        self.emit(&[0x0F, 0x59, 0xCA]);                   // mulps xmm1, xmm2
                        self.emit(&[0x0F, 0x58, 0xC1]);                   // addps xmm0, xmm1
                        self.emit(&[0x41, 0x0F, 0x29, 0x44, 0x8A, 0x10]); // movaps [r10 + rcx*4 + 16], xmm0
                        // Chunk 1: y[i+4..i+8] += vy[i+4..i+8] * dt
                        self.emit(&[0x0F, 0x28, 0x44, 0x8A, 0x10]);       // movaps xmm0, [rdx + rcx*4 + 16]
                        self.emit(&[0x41, 0x0F, 0x28, 0x4C, 0x89, 0x10]); // movaps xmm1, [r9 + rcx*4 + 16]
                        self.emit(&[0x0F, 0x59, 0xCA]);                   // mulps xmm1, xmm2
                        self.emit(&[0x0F, 0x58, 0xC1]);                   // addps xmm0, xmm1
                        self.emit(&[0x0F, 0x29, 0x44, 0x8A, 0x10]);       // movaps [rdx + rcx*4 + 16], xmm0
                        // add rcx, 8
                        self.emit(&[0x48, 0x83, 0xC1, 0x08]);
                        let back = self.emit_jmp_placeholder();
                        self.patch_rel32(back, vec_loop);
                        let exit = self.code.len();
                        self.patch_rel32(exit_patch, exit);
                        return Ok(());
                    }
                    if self.table_base_slots.contains_key(tname) {
                        return Err(format!(
                            "`for {} in {}` : itération non supportée par le backend natif \
                             (utilisez la VM `kora run`)",
                            var, tname
                        ));
                    }
                }
                if let Expr::Var(vname, _) = iter {
                    // Itération générique sur un vec : index en pile + chargement de l'élément.
                    // Le vec est stocké en tableau contigu (qword par élément, ou octet pour les
                    // vec rétrécis u8) avec un en-tête de longueur en [ptr - 8].
                    let arr_info = self.locals.get(vname).cloned();
                    let len_info = if let Some(&lreg) = self.vec_len_regs.get(vname) {
                        Some((None, Some(lreg)))
                    } else if let Some(&lslot) = self.vec_len_slots.get(vname) {
                        Some((Some(lslot), None))
                    } else {
                        None
                    };
                    if let (Some((arr_slot, arr_ty)), Some((len_slot, len_reg))) = (arr_info, len_info) {
                        let elem_ty = match arr_ty {
                            Type::Array(inner) => *inner,
                            _ => Type::I64,
                        };
                        let is_u8 = self.narrow_u8_vecs.contains(vname);
                        let idx_slot = self.alloc_anon_slot();
                        let elem_slot = self.alloc_local(var, elem_ty);
                        // idx = 0
                        self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
                        self.emit_store_slot(idx_slot);
                        self.checked_indices.clear();
                        let loop_start = self.code.len();
                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            continue_patches: Vec::new(),
                        });
                        // cmp idx, len ; jge exit
                        self.emit_load_slot(idx_slot); // rax = idx
                        self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                        if let Some(lreg) = len_reg {
                            self.emit_cmp_reg_reg(1, lreg);
                        } else if let Some(lslot) = len_slot {
                            // cmp rcx, [rbp+len_slot]
                            self.emit(&[0x48, 0x3B, 0x8D]);
                            self.emit_i32(lslot);
                        }
                        let exit_patch = self.emit_jcc_placeholder(0x8D); // jge exit
                        // rdx = base du vec
                        if let Some(&base_reg) = self.var_regs.get(vname) {
                            self.emit_mov_reg_from_reg(2, base_reg); // mov rdx, base_reg
                        } else {
                            self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+arr_slot]
                            self.emit_i32(arr_slot);
                        }
                        self.emit_load_slot(idx_slot); // rax = idx
                        self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                        if is_u8 {
                            // movzx eax, byte [rdx + rcx]
                            self.emit(&[0x0F, 0xB6, 0x04, 0x0A]);
                        } else {
                            // mov rax, [rdx + rcx*8]
                            self.emit(&[0x48, 0x8B, 0x04, 0xCA]);
                        }
                        self.emit_store_var_from_rax(var, elem_slot);
                        for s in body {
                            self.compile_stmt(s)?;
                        }
                        let cont_target = self.code.len();
                        // idx += 1 : inc qword [rbp+idx_slot]
                        self.emit(&[0x48, 0xFF, 0x85]);
                        self.emit_i32(idx_slot);
                        let back = self.emit_jmp_placeholder();
                        self.patch_rel32(back, loop_start);
                        let exit = self.code.len();
                        self.patch_rel32(exit_patch, exit);
                        let ctx = self.loops.pop().unwrap();
                        for p in ctx.break_patches {
                            self.patch_rel32(p, exit);
                        }
                        for p in ctx.continue_patches {
                            self.patch_rel32(p, cont_target);
                        }
                        self.checked_indices.clear();
                        return Ok(());
                    }
                    return Err(format!(
                        "`for {} in {}` : le backend natif ne supporte que l'itération sur un vec ou une table SoA (utilisez `for i in 0..n` ou la VM `kora run`)",
                        var, vname
                    ));
                }
                Err("`for ... in ...` : itérable non supporté par le backend natif".to_string())
            }
            Stmt::Match { .. } => {
                return Err("`match` : non supporte par le backend natif (utilisez `kora run`)".to_string());
            }
            Stmt::Defer { .. } => {
                return Err(
                    "`defer` : non supporte par le backend natif (utilisez `kora run`)".to_string(),
                );
            }
            Stmt::Destructure { .. } => {
                return Err(
                    "destructuration `let (a, b) = ...` : non supporte par le backend natif (utilisez `kora run`)".to_string(),
                );
            }
            Stmt::Region { body, .. } => {
                // `region`: buffers allocated inside the block are released when the block ends.
                // (A `return`/`break`/`continue` leaving the region skips this free; the function
                // epilogue still frees them, so the worst case is a leak, never a double free.)
                let owned_before = self.owned_allocs.len();
                for s in body {
                    self.compile_stmt(s)?;
                }
                if self.owned_allocs.len() > owned_before {
                    let allocs: Vec<(String, i32, bool)> =
                        self.owned_allocs[owned_before..].to_vec();
                    for (aname, aslot, has_header) in allocs {
                        self.emit_load_var_to_rax(&aname, aslot);
                        self.emit_free_owned_ptr_in_rax(has_header);
                    }
                    self.owned_allocs.truncate(owned_before);
                }
                Ok(())
            }
            Stmt::Return { value, .. } => {
                // General Self-Tail-Call Optimization (TCO):
                // `return self(a0, a1, ...)` -> evaluate args into temps, update params, `jmp body_start`!
                // Eliminates stack overflow on deep tail recursion AND cuts call/ret overhead.
                if self.inline_depth == 0 {
                    if let Some(Expr::Call { name, args, .. }) = value {
                        if name == &self.current_fn_name && args.len() == self.current_fn_params.len() {
                            let coerced_args;
                            let args: &[Expr] = match self.fn_defs.get(name) {
                                Some(f) if self.arg_needs_float_coercion(f, args) => {
                                    coerced_args = self.coerce_call_args(f, args);
                                    &coerced_args
                                }
                                _ => args.as_slice(),
                            };
                            // Fast zero-spill TCO for 2-arg self-tail-calls where arg[0] is pure and doesn't reference param[1]
                            if args.len() == 2 && expr_is_pure_leaf(&args[0]) && !expr_clobbers_rdx(&args[0]) {
                                let p0 = self.current_fn_params[0].clone();
                                let p1 = self.current_fn_params[1].clone();
                                let arg0_uses_p1 = expr_uses_var(&args[0], &p1);
                                if !arg0_uses_p1 {
                                    // Evaluate arg[1] -> rdx (wait: safe even if arg[1] contains recursive Call!)
                                    self.compile_expr(&args[1])?;
                                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax
                                    // Now evaluate arg[0] -> rax, store p0, move rdx -> p1
                                    self.compile_expr(&args[0])?;
                                    if let Some((ps0, _)) = self.locals.get(&p0).cloned() {
                                        self.emit_store_var_from_rax(&p0, ps0);
                                    }
                                    if let Some((ps1, _)) = self.locals.get(&p1).cloned() {
                                        if let Some(&r1) = self.var_regs.get(&p1) {
                                            self.emit_mov_reg_from_reg(r1, 2); // mov r1, rdx
                                        } else {
                                            self.emit(&[0x48, 0x89, 0x95]); // mov [rbp+ps1], rdx
                                            self.emit_i32(ps1);
                                        }
                                    }
                                    let back = self.emit_jmp_placeholder();
                                    self.patch_rel32(back, self.current_fn_body_off);
                                    return Ok(());
                                }
                            }
                            let mut tmp_slots = Vec::with_capacity(args.len());
                            for a in args {
                                self.compile_expr(a)?;
                                let s = self.alloc_anon_slot();
                                self.emit_store_slot(s);
                                tmp_slots.push(s);
                            }
                            let params = self.current_fn_params.clone();
                            for (pname, ts) in params.iter().zip(tmp_slots.into_iter()) {
                                if let Some((pslot, _)) = self.locals.get(pname).cloned() {
                                    self.emit_load_slot(ts);
                                    self.emit_store_var_from_rax(pname, pslot);
                                }
                            }
                            let back = self.emit_jmp_placeholder();
                            self.patch_rel32(back, self.current_fn_body_off);
                            return Ok(());
                        }
                    }
                }
                if let Some(e) = value {
                    // Retour d'un entier depuis une fonction `-> f64` : conversion i64 -> f64.
                    if self.current_fn_ret.is_float() && !self.infer_expr_type(e).is_float() {
                        self.compile_expr(e)?;
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]); // movq rax, xmm0
                    } else {
                        self.compile_expr(e)?;
                    }
                }
                let p = self.emit_jmp_placeholder();
                self.epilogue_patches.push(p);
                Ok(())
            }
            Stmt::Expr { expr, .. } => self.compile_expr(expr),
            Stmt::Break(_) => {
                let p = self.emit_jmp_placeholder();
                if let Some(l) = self.loops.last_mut() {
                    l.break_patches.push(p);
                }
                Ok(())
            }
            Stmt::Continue(_) => {
                let p = self.emit_jmp_placeholder();
                if let Some(l) = self.loops.last_mut() {
                    l.continue_patches.push(p);
                }
                Ok(())
            }
        }
    }

    fn infer_expr_type(&self, expr: &Expr) -> Type {
        match expr {
            Expr::Int(_, _) => Type::I64,
            Expr::Float(_, _) => Type::F64,
            Expr::Bool(_, _) => Type::Bool,
            Expr::Str(_, _) => Type::Str,
            Expr::Var(n, _) => self
                .locals
                .get(n)
                .map(|(_, t)| t.clone())
                .unwrap_or(Type::I64),
            Expr::Unary { rhs, .. } => self.infer_expr_type(rhs),
            Expr::Binary { op, lhs, rhs, .. } => {
                if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or) {
                    Type::Bool
                } else if matches!(op, BinOp::Add | BinOp::Mul)
                    && (matches!(self.infer_expr_type(lhs), Type::Str)
                        || matches!(self.infer_expr_type(rhs), Type::Str))
                {
                    Type::Str
                } else if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr) {
                    Type::I64
                } else if self.infer_expr_type(lhs).is_float() || self.infer_expr_type(rhs).is_float() {
                    Type::F64
                } else {
                    Type::I64
                }
            }
            Expr::Index { obj, .. } => match self.infer_expr_type(obj) {
                Type::Array(inner) => *inner,
                _ => Type::I64,
            },
            Expr::Call { name, args, .. } => {
                if (name == "min" || name == "max") && args.len() == 2 {
                    let a = self.infer_expr_type(&args[0]);
                    let b = self.infer_expr_type(&args[1]);
                    if a.is_float() || b.is_float() {
                        Type::F64
                    } else if matches!(a, Type::Str) && matches!(b, Type::Str) {
                        Type::Str
                    } else {
                        Type::I64
                    }
                } else if name == "sqrt"
                    || name == "clock_ms"
                    || name == "abs_f64"
                    || name == "floor"
                    || name == "ceil"
                    || name == "round"
                    || name == "sin"
                    || name == "cos"
                    || name == "exp"
                    || name == "ln"
                    || name == "pow"
                {
                    Type::F64
                } else if matches!(
                    name.as_str(),
                    "arg_str"
                        | "read_file"
                        | "str_concat"
                        | "str_slice"
                        | "int_to_str"
                        | "env_get"
                        | "input"
                        | "str_upper"
                        | "str_lower"
                        | "str_trim"
                        | "str_repeat"
                        | "str_char"
                        | "str_from_code"
                        | "ptr_str"
                ) {
                    Type::Str
                } else if matches!(
                    name.as_str(),
                    "str_eq"
                        | "str_contains"
                        | "file_exists"
                        | "delete_file"
                        | "str_starts_with"
                        | "str_ends_with"
                ) {
                    Type::Bool
                } else if matches!(
                    name.as_str(),
                    "str_len"
                        | "str_to_int"
                        | "write_file"
                        | "arg_count"
                        | "arg_int"
                        | "now_ms"
                        | "str_find"
                        | "str_cmp"
                        | "str_code"
                ) {
                    Type::I64
                } else {
                    self.fn_defs
                        .get(name)
                        .map(|f| f.ret_ty.clone())
                        .unwrap_or(Type::I64)
                }
            }
            Expr::Cast { ty, .. } => ty.clone(),
            Expr::TableNew { struct_name, .. } => Type::Table(struct_name.clone()),
            Expr::VecNew { elem_ty, .. } => Type::Array(Box::new(elem_ty.clone())),
            _ => Type::I64,
        }
    }

    fn compile_expr(&mut self, expr: &Expr) -> Result<(), String> {
        match expr {
            Expr::Int(v, _) => {
                if *v == 0 {
                    self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
                } else if *v >= i32::MIN as i64 && *v <= i32::MAX as i64 {
                    self.emit(&[0x48, 0xC7, 0xC0]); // mov rax, imm32 (sign-extended)
                    self.emit_i32(*v as i32);
                } else {
                    self.emit(&[0x48, 0xB8]); // movabs rax, imm64
                    self.emit_i64(*v);
                }
                Ok(())
            }
            Expr::Float(f, _) => {
                self.emit(&[0x48, 0xB8]);
                self.emit_i64(f.to_bits() as i64);
                Ok(())
            }
            Expr::Bool(b, _) => {
                if *b {
                    self.emit(&[0xB8, 0x01, 0x00, 0x00, 0x00]);
                } else {
                    self.emit(&[0x31, 0xC0]);
                }
                Ok(())
            }
            Expr::Str(s, _) => {
                self.emit_lea_str(s);
                self.emit(&[0x48, 0x89, 0xC8]); // mov rax, rcx
                Ok(())
            }
            Expr::Var(name, _) => {
                // Constante de premier niveau uniquement (une variable locale du meme nom,
                // eventuellement flottante, reste lue depuis son emplacement).
                if !self.locals.contains_key(name) {
                    if let Some(&k) = self.const_ints.get(name) {
                        if k == 0 {
                            self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
                            return Ok(());
                        } else if k >= i32::MIN as i64 && k <= i32::MAX as i64 {
                            self.emit(&[0x48, 0xC7, 0xC0]); // mov rax, imm32 (sign-extended)
                            self.emit_i32(k as i32);
                            return Ok(());
                        }
                    }
                }
                let (slot, _) = self
                    .locals
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("Variable inconnue: {}", name))?;
                self.emit_load_var_to_rax(name, slot);
                Ok(())
            }
            Expr::Unary { op, rhs, .. } => {
                let is_f = self.infer_expr_type(rhs).is_float();
                self.compile_expr(rhs)?;
                match op {
                    UnOp::Neg if is_f => {
                        self.emit(&[0x48, 0xB9]); // movabs rcx, 0x8000_0000_0000_0000
                        self.emit_i64(0x8000_0000_0000_0000u64 as i64);
                        self.emit(&[0x48, 0x31, 0xC8]); // xor rax, rcx
                    }
                    UnOp::Neg => self.emit(&[0x48, 0xF7, 0xD8]), // neg rax
                    UnOp::Not => {
                        self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
                        self.emit(&[0x0F, 0x94, 0xC0]); // sete al
                        self.emit(&[0x48, 0x0F, 0xB6, 0xC0]); // movzx rax, al
                    }
                }
                Ok(())
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                if *op == BinOp::And {
                    self.compile_expr(lhs)?;
                    self.emit(&[0x48, 0x85, 0xC0]);
                    let short = self.emit_jz_placeholder();
                    self.compile_expr(rhs)?;
                    self.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x95, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                    let end = self.emit_jmp_placeholder();
                    let short_off = self.code.len();
                    self.patch_rel32(short, short_off);
                    self.emit(&[0x48, 0x31, 0xC0]);
                    let end_off = self.code.len();
                    self.patch_rel32(end, end_off);
                    return Ok(());
                }
                if *op == BinOp::Or {
                    self.compile_expr(lhs)?;
                    self.emit(&[0x48, 0x85, 0xC0]);
                    let short = self.emit_jcc_placeholder(0x85); // jnz
                    self.compile_expr(rhs)?;
                    self.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x95, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                    let end = self.emit_jmp_placeholder();
                    let short_off = self.code.len();
                    self.patch_rel32(short, short_off);
                    self.emit(&[0xB8, 0x01, 0x00, 0x00, 0x00]);
                    let end_off = self.code.len();
                    self.patch_rel32(end, end_off);
                    return Ok(());
                }

                // String comparisons via __kora_str_eq / __kora_str_cmp
                if matches!(
                    op,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                ) && (matches!(self.infer_expr_type(lhs), Type::Str)
                    || matches!(self.infer_expr_type(rhs), Type::Str))
                {
                    let lhs_slot = self.alloc_anon_slot();
                    self.compile_expr(lhs)?;
                    self.emit_store_slot(lhs_slot);
                    self.compile_expr(rhs)?;
                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax
                    self.emit_load_slot(lhs_slot);
                    self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                    if matches!(op, BinOp::Eq | BinOp::Ne) {
                        self.emit_call_rel(RelocTarget::StrEqHelper);
                        if *op == BinOp::Ne {
                            self.emit(&[0x48, 0x83, 0xF0, 0x01]); // xor rax, 1
                        }
                    } else {
                        self.emit_call_rel(RelocTarget::StrCmpHelper);
                        self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
                        let cc = match op {
                            BinOp::Lt => 0x9C, // setl
                            BinOp::Le => 0x9E, // setle
                            BinOp::Gt => 0x9F, // setg
                            BinOp::Ge => 0x9D, // setge
                            _ => unreachable!(),
                        };
                        self.emit(&[0x0F, cc, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]); // setcc al; movzx rax, al
                    }
                    return Ok(());
                }

                // String concatenation: "a" + "b"
                if *op == BinOp::Add
                    && (matches!(self.infer_expr_type(lhs), Type::Str)
                        || matches!(self.infer_expr_type(rhs), Type::Str))
                {
                    let lhs_slot = self.alloc_anon_slot();
                    self.compile_expr(lhs)?;
                    self.emit_store_slot(lhs_slot);
                    self.compile_expr(rhs)?;
                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax
                    self.emit_load_slot(lhs_slot);
                    self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                    self.emit_call_rel(RelocTarget::StrConcatHelper);
                    return Ok(());
                }

                // String repetition: "ab" * 3
                if *op == BinOp::Mul
                    && (matches!(self.infer_expr_type(lhs), Type::Str)
                        || matches!(self.infer_expr_type(rhs), Type::Str))
                {
                    let str_is_lhs = matches!(self.infer_expr_type(lhs), Type::Str);
                    let s_slot = self.alloc_anon_slot();
                    if str_is_lhs {
                        self.compile_expr(lhs)?;
                        self.emit_store_slot(s_slot);
                        self.compile_expr(rhs)?;
                    } else {
                        self.compile_expr(rhs)?;
                        self.emit_store_slot(s_slot);
                        self.compile_expr(lhs)?;
                    }
                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax (n)
                    self.emit_load_slot(s_slot);
                    self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax (s)
                    self.emit_call_rel(RelocTarget::StrRepeatHelper);
                    return Ok(());
                }

                // SSE2 scalar double arithmetic & comparisons (direct register-to-register!)
                let lhs_f = self.infer_expr_type(lhs).is_float();
                let rhs_f = self.infer_expr_type(rhs).is_float();
                if lhs_f || rhs_f {
                    match op {
                        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                            self.compile_f64_to_xmm(expr, 0)?;
                            self.emit_movq_gpr_xmm(0, 0); // movq rax, xmm0
                        }
                        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                            if !expr_has_call(rhs) {
                                self.compile_f64_to_xmm(lhs, 0)?;
                                self.compile_f64_to_xmm(rhs, 1)?;
                            } else {
                                self.compile_f64_to_xmm(lhs, 0)?;
                                let tmp = self.alloc_anon_slot();
                                self.emit_movsd_rbp_xmm(tmp, 0);
                                self.compile_f64_to_xmm(rhs, 1)?;
                                self.emit_movsd_xmm_rbp(0, tmp);
                            }
                            self.emit_ucomisd(0, 1);
                            let cc = match op {
                                BinOp::Eq => 0x94, // sete
                                BinOp::Ne => 0x95, // setne
                                BinOp::Lt => 0x92, // setb
                                BinOp::Le => 0x96, // setbe
                                BinOp::Gt => 0x97, // seta
                                BinOp::Ge => 0x93, // setae
                                _ => unreachable!(),
                            };
                            self.emit(&[0x0F, cc, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                        }
                        _ => return Err("Opérateur flottant non supporté".to_string()),
                    }
                    return Ok(());
                }

                // LEA peephole: integer `var + imm`, `var + var`, `var - imm` in 1 instruction!
                if matches!(op, BinOp::Add | BinOp::Sub) {
                    if let Expr::Var(lname, _) = lhs.as_ref() {
                        if let Some(&lreg) = self.var_regs.get(lname) {
                            match (op, rhs.as_ref()) {
                                (BinOp::Add, Expr::Int(imm, _))
                                    if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 =>
                                {
                                    self.emit_lea_reg_disp(0, lreg, *imm as i32);
                                    return Ok(());
                                }
                                (BinOp::Sub, Expr::Int(imm, _))
                                    if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 =>
                                {
                                    if let Some(neg) = (0i32).checked_sub(*imm as i32) {
                                        self.emit_lea_reg_disp(0, lreg, neg);
                                        return Ok(());
                                    }
                                }
                                (BinOp::Add, Expr::Var(rname, _)) => {
                                    if let Some(&rreg) = self.var_regs.get(rname) {
                                        self.emit_lea_reg_add(0, lreg, rreg);
                                        return Ok(());
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    if *op == BinOp::Add {
                        if let Expr::Int(imm, _) = lhs.as_ref() {
                            if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 {
                                if let Expr::Var(rname, _) = rhs.as_ref() {
                                    if let Some(&rreg) = self.var_regs.get(rname) {
                                        self.emit_lea_reg_disp(0, rreg, *imm as i32);
                                        return Ok(());
                                    }
                                }
                            }
                        }
                    }
                }

                // Peephole: rhs is small immediate int for +, -, *, /, %, <, <=, >, >=, ==, !=
                if let Expr::Int(imm, _) = rhs.as_ref() {
                    if *op == BinOp::Mod && *imm >= 2 && (*imm & (*imm - 1)) != 0 {
                        // Exact magic-number signed modulo (replaces ~60-cycle idiv with ~6-cycle imul!)
                        self.compile_expr(lhs)?;
                        self.emit_div_mod_const(*imm, true);
                        return Ok(());
                    }
                    if *op == BinOp::Div && *imm >= 2 && (*imm & (*imm - 1)) != 0 {
                        // Exact magic-number signed division
                        self.compile_expr(lhs)?;
                        self.emit_div_mod_const(*imm, false);
                        return Ok(());
                    }
                    if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 {
                        match op {
                            BinOp::Add => {
                                self.compile_expr(lhs)?;
                                self.emit(&[0x48, 0x05]); // add rax, imm32
                                self.emit_i32(*imm as i32);
                                return Ok(());
                            }
                            BinOp::Sub => {
                                self.compile_expr(lhs)?;
                                self.emit(&[0x48, 0x2D]); // sub rax, imm32
                                self.emit_i32(*imm as i32);
                                return Ok(());
                            }
                            BinOp::Mul => {
                                self.compile_expr(lhs)?;
                                if *imm == 2 {
                                    self.emit(&[0x48, 0x01, 0xC0]); // add rax, rax
                                } else if *imm == 3 {
                                    self.emit(&[0x48, 0x8D, 0x04, 0x40]); // lea rax, [rax + rax*2]
                                } else {
                                    self.emit(&[0x48, 0x69, 0xC0]); // imul rax, rax, imm32
                                    self.emit_i32(*imm as i32);
                                }
                                return Ok(());
                            }
                            BinOp::Mod if *imm > 0 && (*imm & (*imm - 1)) == 0 => {
                                // Exact signed modulo by power of 2 for ALL i64 (including negative!):
                                //   cqo; and rdx, (imm - 1); add rax, rdx; and rax, (imm - 1); sub rax, rdx
                                let mask = (*imm - 1) as i32;
                                self.compile_expr(lhs)?;
                                self.emit(&[0x48, 0x99]);       // cqo
                                self.emit(&[0x48, 0x81, 0xE2]); // and rdx, mask
                                self.emit_i32(mask);
                                self.emit(&[0x48, 0x01, 0xD0]); // add rax, rdx
                                self.emit(&[0x48, 0x25]);       // and rax, mask
                                self.emit_i32(mask);
                                self.emit(&[0x48, 0x29, 0xD0]); // sub rax, rdx
                                return Ok(());
                            }
                            BinOp::Div if *imm > 0 && (*imm & (*imm - 1)) == 0 => {
                                // Exact signed division by power of 2 for ALL i64 (including negative!):
                                //   cqo; and rdx, (imm - 1); add rax, rdx; sar rax, shift
                                let shift = imm.trailing_zeros() as u8;
                                let mask = (*imm - 1) as i32;
                                self.compile_expr(lhs)?;
                                self.emit(&[0x48, 0x99]);       // cqo
                                if shift == 1 {
                                    self.emit(&[0x48, 0x29, 0xD0]); // sub rax, rdx (since rdx is -1 if neg, 0 if pos!)
                                    self.emit(&[0x48, 0xD1, 0xF8]); // sar rax, 1
                                } else {
                                    self.emit(&[0x48, 0x81, 0xE2]); // and rdx, mask
                                    self.emit_i32(mask);
                                    self.emit(&[0x48, 0x01, 0xD0]); // add rax, rdx
                                    self.emit(&[0x48, 0xC1, 0xF8, shift]); // sar rax, shift
                                }
                                return Ok(());
                            }
                            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                                self.compile_expr(lhs)?;
                                self.emit(&[0x48, 0x3D]); // cmp rax, imm32
                                self.emit_i32(*imm as i32);
                                self.emit_setcc(*op);
                                return Ok(());
                            }
                            _ => {}
                        }
                    }
                }

                // Zero-spill peephole: rhs is a local variable (register or memory, no anonymous slot!)
                if let Expr::Var(rname, _) = rhs.as_ref() {
                    if let Some((rslot, _)) = self.locals.get(rname).cloned() {
                        let rreg = self.var_regs.get(rname).copied();
                        match op {
                            BinOp::Add => {
                                self.compile_expr(lhs)?;
                                if let Some(r) = rreg {
                                    self.emit_add_rax_reg(r);
                                } else {
                                    self.emit(&[0x48, 0x03, 0x85]); // add rax, [rbp+rslot]
                                    self.emit_i32(rslot);
                                }
                                return Ok(());
                            }
                            BinOp::Sub => {
                                self.compile_expr(lhs)?;
                                if let Some(r) = rreg {
                                    self.emit_sub_rax_reg(r);
                                } else {
                                    self.emit(&[0x48, 0x2B, 0x85]); // sub rax, [rbp+rslot]
                                    self.emit_i32(rslot);
                                }
                                return Ok(());
                            }
                            BinOp::Mul => {
                                self.compile_expr(lhs)?;
                                if let Some(r) = rreg {
                                    self.emit_imul_rax_reg(r);
                                } else {
                                    self.emit(&[0x48, 0x0F, 0xAF, 0x85]); // imul rax, [rbp+rslot]
                                    self.emit_i32(rslot);
                                }
                                return Ok(());
                            }
                            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                                self.compile_expr(lhs)?;
                                if let Some(r) = rreg {
                                    self.emit_cmp_rax_reg(r);
                                } else {
                                    self.emit(&[0x48, 0x3B, 0x85]); // cmp rax, [rbp+rslot]
                                    self.emit_i32(rslot);
                                }
                                self.emit_setcc(*op);
                                return Ok(());
                            }
                            _ => {}
                        }
                    }
                }

                // Symmetric peephole: lhs is small immediate int for `*` (e.g. `3 * n`)
                if *op == BinOp::Mul {
                    if let Expr::Int(imm, _) = lhs.as_ref() {
                        if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 {
                            self.compile_expr(rhs)?;
                            if *imm == 2 {
                                self.emit(&[0x48, 0x01, 0xC0]); // add rax, rax
                            } else if *imm == 3 {
                                self.emit(&[0x48, 0x8D, 0x04, 0x40]); // lea rax, [rax + rax*2]
                            } else {
                                self.emit(&[0x48, 0x69, 0xC0]); // imul rax, rax, imm32
                                self.emit_i32(*imm as i32);
                            }
                            return Ok(());
                        }
                    }
                }

                let lhs_slot = self.alloc_anon_slot();
                self.compile_expr(lhs)?;
                self.emit_store_slot(lhs_slot);
                self.compile_expr(rhs)?;
                self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax (rhs)
                self.emit_load_slot(lhs_slot); // mov rax, [rbp+lhs_slot] (lhs)
                match op {
                    BinOp::Add => self.emit(&[0x48, 0x01, 0xC8]),
                    BinOp::Sub => self.emit(&[0x48, 0x29, 0xC8]),
                    BinOp::Mul => self.emit(&[0x48, 0x0F, 0xAF, 0xC1]),
                    BinOp::Div => self.emit_div_mod_checked(false),
                    BinOp::Mod => self.emit_div_mod_checked(true),
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        self.emit(&[0x48, 0x39, 0xC8]); // cmp rax, rcx
                        self.emit_setcc(*op);
                    }
                    BinOp::BitAnd => self.emit(&[0x48, 0x21, 0xC8]), // and rax, rcx
                    BinOp::BitOr => self.emit(&[0x48, 0x09, 0xC8]),  // or rax, rcx
                    BinOp::BitXor => self.emit(&[0x48, 0x31, 0xC8]), // xor rax, rcx
                    BinOp::Shl => self.emit(&[0x48, 0xD3, 0xE0]),    // shl rax, cl
                    BinOp::Shr => self.emit(&[0x48, 0xD3, 0xF8]),    // sar rax, cl
                    BinOp::And | BinOp::Or => unreachable!(),
                }
                Ok(())
            }
            Expr::Call { name, args, .. } => {
                // Stdlib etendue (lot 1) : builtins VM uniquement, refus explicite en natif.
                if matches!(
                    name.as_str(),
                    "path_join"
                        | "path_basename"
                        | "path_dirname"
                        | "path_ext"
                        | "random_seed"
                        | "random_int"
                        | "random_f64"
                        | "unix_ms"
                        | "json_escape"
                        | "format_f64"
                        | "map_new"
                        | "map_set"
                        | "map_get"
                        | "map_has"
                        | "map_delete"
                        | "map_len"
                        | "map_key_at"
                        | "set_new"
                        | "set_add"
                        | "set_has"
                        | "set_remove"
                        | "set_len"
                        | "set_at"
                        | "queue_new"
                        | "queue_push"
                        | "queue_pop"
                        | "queue_peek"
                        | "queue_len"
                        | "json_valid"
                        | "json_has"
                        | "json_get_str"
                        | "json_get_int"
                        | "net_connect"
                        | "net_send"
                        | "net_recv"
                        | "net_close"
                ) {
                    return Err(format!(
                        "`{}` : non supporte par le backend natif (utilisez `kora run`)",
                        name
                    ));
                }
                // Conversion implicite i64 -> f64 des arguments vers les paramètres flottants.
                let coerced_args;
                let args: &[Expr] = match self.fn_defs.get(name) {
                    Some(f) if self.arg_needs_float_coercion(f, args) => {
                        coerced_args = self.coerce_call_args(f, args);
                        &coerced_args
                    }
                    _ => args.as_slice(),
                };
                if name == "now_ms" && args.is_empty() {
                    self.emit_call_iat(IMP_GET_TICK_COUNT64);
                    return Ok(());
                }
                if name == "clock_ms" && args.is_empty() {
                    // Millisecondes écoulées depuis le démarrage, en f64 (même
                    // sémantique que la VM : elapsed depuis le lancement).
                    self.emit_call_iat(IMP_GET_TICK_COUNT64);
                    self.emit(&[0x48, 0x8B, 0x0D]); // mov rcx, [rip+BSS_START_TICK_OFF]
                    self.emit_bss_reloc(BSS_START_TICK_OFF);
                    self.emit(&[0x48, 0x29, 0xC8]); // sub rax, rcx
                    self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                    self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]); // movq rax, xmm0
                    return Ok(());
                }
                if name == "sleep_ms" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                    self.emit_call_iat(IMP_SLEEP);
                    return Ok(());
                }
                if name == "arg_count" && args.is_empty() {
                    self.emit_call_rel(RelocTarget::ArgCountHelper);
                    return Ok(());
                }
                if name == "arg_int" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                    self.emit_call_rel(RelocTarget::ArgIntHelper);
                    return Ok(());
                }
                if name == "arg_str" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::ArgStrHelper);
                    return Ok(());
                }
                if name == "file_exists" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::FileExistsHelper);
                    return Ok(());
                }
                if name == "delete_file" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::DeleteFileHelper);
                    return Ok(());
                }
                if name == "env_get" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::EnvGetHelper);
                    return Ok(());
                }
                if name == "input" && args.is_empty() {
                    self.emit_call_rel(RelocTarget::InputHelper);
                    return Ok(());
                }
                if name == "abs_f64" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0xB9]);
                    self.emit_i64(0x7FFF_FFFF_FFFF_FFFFu64 as i64);
                    self.emit(&[0x48, 0x21, 0xC8]); // and rax, rcx
                    return Ok(());
                }
                if name == "floor" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::FloorF64Helper);
                    return Ok(());
                }
                if name == "ceil" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0xB9]);
                    self.emit_i64(0x8000_0000_0000_0000u64 as i64);
                    self.emit(&[0x48, 0x31, 0xC8]); // -x
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::FloorF64Helper);
                    self.emit(&[0x48, 0xB9]);
                    self.emit_i64(0x8000_0000_0000_0000u64 as i64);
                    self.emit(&[0x48, 0x31, 0xC8]); // -floor(-x)
                    return Ok(());
                }
                if name == "round" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC0]); // xmm0 = x
                    self.emit(&[0x48, 0xB8]);
                    self.emit_i64(0.5f64.to_bits() as i64);
                    self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]); // xmm1 = 0.5
                    self.emit(&[0xF2, 0x0F, 0x58, 0xC1]);       // xmm0 = x + 0.5
                    self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC1]); // rcx = x + 0.5
                    self.emit_call_rel(RelocTarget::FloorF64Helper);
                    return Ok(());
                }
                if name == "sin" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::SinF64Helper);
                    return Ok(());
                }
                if name == "cos" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::CosF64Helper);
                    return Ok(());
                }
                if name == "exp" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::ExpF64Helper);
                    return Ok(());
                }
                if name == "ln" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !is_f {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::LnF64Helper);
                    return Ok(());
                }
                if name == "pow" && args.len() == 2 {
                    let s0 = self.alloc_anon_slot();
                    let f0 = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if !f0 {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit_store_slot(s0);
                    let f1 = self.infer_expr_type(&args[1]).is_float();
                    self.compile_expr(&args[1])?;
                    if !f1 {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                    }
                    self.emit(&[0x48, 0x89, 0xC2]); // rdx = y
                    self.emit_load_slot(s0);
                    self.emit(&[0x48, 0x89, 0xC1]); // rcx = x
                    self.emit_call_rel(RelocTarget::PowF64Helper);
                    return Ok(());
                }
                if name == "read_file" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::ReadFileHelper);
                    return Ok(());
                }
                if name == "write_file" && args.len() == 2 {
                    let s0 = self.alloc_anon_slot();
                    self.compile_expr(&args[0])?;
                    self.emit_store_slot(s0);
                    self.compile_expr(&args[1])?;
                    self.emit(&[0x48, 0x89, 0xC2]); // rdx = content
                    self.emit_load_slot(s0);
                    self.emit(&[0x48, 0x89, 0xC1]); // rcx = path
                    self.emit_call_rel(RelocTarget::WriteFileHelper);
                    return Ok(());
                }
                if (name == "str_len" || (name == "len" && matches!(self.infer_expr_type(&args[0]), Type::Str)))
                    && args.len() == 1
                {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrLenHelper);
                    return Ok(());
                }
                // `len(v)` on a vec[T] variable: pinned length register or length slot
                if name == "len" && args.len() == 1 {
                    if let Expr::Var(vname, _) = &args[0] {
                        if let Some(&lreg) = self.vec_len_regs.get(vname) {
                            self.emit_mov_rax_from_reg(lreg);
                            return Ok(());
                        }
                        if let Some(&len_slot) = self.vec_len_slots.get(vname) {
                            self.emit_load_slot(len_slot);
                            return Ok(());
                        }
                    }
                }
                if name == "str_eq" && args.len() == 2 {
                    let s0 = self.alloc_anon_slot();
                    self.compile_expr(&args[0])?;
                    self.emit_store_slot(s0);
                    self.compile_expr(&args[1])?;
                    self.emit(&[0x48, 0x89, 0xC2]);
                    self.emit_load_slot(s0);
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrEqHelper);
                    return Ok(());
                }
                if name == "str_concat" && args.len() == 2 {
                    let s0 = self.alloc_anon_slot();
                    self.compile_expr(&args[0])?;
                    self.emit_store_slot(s0);
                    self.compile_expr(&args[1])?;
                    self.emit(&[0x48, 0x89, 0xC2]);
                    self.emit_load_slot(s0);
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrConcatHelper);
                    return Ok(());
                }
                if name == "str_contains" && args.len() == 2 {
                    let s0 = self.alloc_anon_slot();
                    self.compile_expr(&args[0])?;
                    self.emit_store_slot(s0);
                    self.compile_expr(&args[1])?;
                    self.emit(&[0x48, 0x89, 0xC2]);
                    self.emit_load_slot(s0);
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrContainsHelper);
                    return Ok(());
                }
                if name == "str_slice" && args.len() == 3 {
                    let s0 = self.alloc_anon_slot();
                    let s1 = self.alloc_anon_slot();
                    self.compile_expr(&args[0])?;
                    self.emit_store_slot(s0);
                    self.compile_expr(&args[1])?;
                    self.emit_store_slot(s1);
                    self.compile_expr(&args[2])?;
                    self.emit(&[0x49, 0x89, 0xC0]); // r8 = end
                    self.emit_load_slot(s1);
                    self.emit(&[0x48, 0x89, 0xC2]); // rdx = start
                    self.emit_load_slot(s0);
                    self.emit(&[0x48, 0x89, 0xC1]); // rcx = s
                    self.emit_call_rel(RelocTarget::StrSliceHelper);
                    return Ok(());
                }
                if name == "str_to_int" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrToIntHelper);
                    return Ok(());
                }
                if name == "int_to_str" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::IntToStrHelper);
                    return Ok(());
                }
                // --- Batteries incluses : chaînes ---
                if name == "str_upper" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrUpperHelper);
                    return Ok(());
                }
                if name == "str_lower" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrLowerHelper);
                    return Ok(());
                }
                if name == "str_trim" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrTrimHelper);
                    return Ok(());
                }
                if name == "str_from_code" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]);
                    self.emit_call_rel(RelocTarget::StrFromCodeHelper);
                    return Ok(());
                }
                if matches!(
                    name.as_str(),
                    "str_find"
                        | "str_starts_with"
                        | "str_ends_with"
                        | "str_cmp"
                        | "str_repeat"
                        | "str_char"
                        | "str_code"
                ) && args.len() == 2
                {
                    let helper = match name.as_str() {
                        "str_find" => RelocTarget::StrFindHelper,
                        "str_starts_with" => RelocTarget::StrStartsHelper,
                        "str_ends_with" => RelocTarget::StrEndsHelper,
                        "str_cmp" => RelocTarget::StrCmpHelper,
                        "str_repeat" => RelocTarget::StrRepeatHelper,
                        "str_char" => RelocTarget::StrCharHelper,
                        "str_code" => RelocTarget::StrCodeHelper,
                        _ => unreachable!(),
                    };
                    let s0 = self.alloc_anon_slot();
                    self.compile_expr(&args[0])?;
                    self.emit_store_slot(s0);
                    self.compile_expr(&args[1])?;
                    self.emit(&[0x48, 0x89, 0xC2]); // rdx = arg1
                    self.emit_load_slot(s0);
                    self.emit(&[0x48, 0x89, 0xC1]); // rcx = arg0
                    self.emit_call_rel(helper);
                    return Ok(());
                }
                if (name == "min" || name == "max") && args.len() == 2 {
                    let both_str = matches!(self.infer_expr_type(&args[0]), Type::Str)
                        && matches!(self.infer_expr_type(&args[1]), Type::Str);
                    let is_f = self.infer_expr_type(&args[0]).is_float()
                        || self.infer_expr_type(&args[1]).is_float();
                    if both_str && !is_f {
                        let s0 = self.alloc_anon_slot();
                        let s1 = self.alloc_anon_slot();
                        self.compile_expr(&args[0])?;
                        self.emit_store_slot(s0);
                        self.compile_expr(&args[1])?;
                        self.emit_store_slot(s1);
                        self.emit(&[0x48, 0x89, 0xC2]); // rdx = b
                        self.emit_load_slot(s0);
                        self.emit(&[0x48, 0x89, 0xC1]); // rcx = a
                        self.emit_call_rel(RelocTarget::StrCmpHelper); // rax = cmp(a, b)
                        self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
                        self.emit_load_slot(s1);
                        self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax (b)
                        self.emit_load_slot(s0); // rax = a
                        if name == "min" {
                            self.emit_cmovcc_rr(0x4F, 0, 1); // cmovg rax, rcx
                        } else {
                            self.emit_cmovcc_rr(0x4C, 0, 1); // cmovl rax, rcx
                        }
                    } else if is_f {
                        self.compile_f64_to_xmm(&args[0], 0)?;
                        self.compile_f64_to_xmm(&args[1], 1)?;
                        if name == "min" {
                            self.emit(&[0xF2, 0x0F, 0x5D, 0xC1]); // minsd xmm0, xmm1
                        } else {
                            self.emit(&[0xF2, 0x0F, 0x5F, 0xC1]); // maxsd xmm0, xmm1
                        }
                        self.emit_movq_gpr_xmm(0, 0);
                    } else {
                        let s0 = self.alloc_anon_slot();
                        self.compile_expr(&args[0])?;
                        self.emit_store_slot(s0);
                        self.compile_expr(&args[1])?;
                        self.emit(&[0x48, 0x89, 0xC1]); // rcx = b
                        self.emit_load_slot(s0); // rax = a
                        self.emit_cmp_reg_reg(0, 1); // cmp rax, rcx
                        if name == "min" {
                            self.emit_cmovcc_rr(0x4F, 0, 1); // cmovg rax, rcx
                        } else {
                            self.emit_cmovcc_rr(0x4C, 0, 1); // cmovl rax, rcx
                        }
                    }
                    return Ok(());
                }
                if name == "sqrt" && args.len() == 1 {
                    let is_f = self.infer_expr_type(&args[0]).is_float();
                    self.compile_expr(&args[0])?;
                    if is_f {
                        self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC0]); // movq xmm0, rax
                    } else {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                    }
                    self.emit(&[0xF2, 0x0F, 0x51, 0xC0]); // sqrtsd xmm0, xmm0
                    self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]); // movq rax, xmm0
                    return Ok(());
                }
                if name == "print" && args.len() == 1 {
                    match &args[0] {
                        Expr::Str(s, _) => {
                            let with_nl = format!("{}\n", s);
                            let (_, len) = self.intern_str(&with_nl);
                            self.emit_lea_str(&with_nl);
                            self.emit(&[0x48, 0xC7, 0xC2]); // mov rdx, len
                            self.emit_i32(len as i32);
                            self.emit_call_rel(RelocTarget::PrintStrHelper);
                            return Ok(());
                        }
                        other => {
                            let ty = self.infer_expr_type(other);
                            self.compile_expr(other)?;
                            self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                            if ty.is_float() {
                                self.emit_call_rel(RelocTarget::PrintF64Helper);
                            } else if matches!(ty, Type::Str) {
                                self.emit_call_rel(RelocTarget::PrintCstrHelper);
                            } else {
                                self.emit_call_rel(RelocTarget::PrintI64Helper);
                            }
                            return Ok(());
                        }
                    }
                }
                if name == "abs" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x85, 0xC0, 0x79, 0x03, 0x48, 0xF7, 0xD8]);
                    return Ok(());
                }

                // ---- Win32 FFI / accès mémoire brut (apps fenêtrées) ----
                // win("NomFonctionWin32", arg0, arg1, ...) -> rax
                // Le premier argument doit être un littéral de chaîne : la fonction est
                // résolue à la compilation vers son slot IAT (kernel32/user32/gdi32/comdlg32).
                if name == "win" {
                    if self.linux {
                        return Err(
                            "win(...) n'est pas supporté pour la cible Linux (ELF) : la FFI Win32 (user32/gdi32/comdlg32) est réservée à Windows ; mem_alloc/mem_load/mem_store/fn_addr/ptr_str restent disponibles"
                                .to_string(),
                        );
                    }
                    let fn_name = match args.first() {
                        Some(Expr::Str(s, _)) => s.clone(),
                        _ => {
                            return Err(
                                "win(...) attend un littéral de chaîne (nom de fonction Win32) en premier argument"
                                    .to_string(),
                            )
                        }
                    };
                    // Helpers internes kernel32 utilisables directement via win(...)
                    let (slot, is_gui) = match win32_slot(&fn_name) {
                        Some(v) => v,
                        None => {
                            return Err(format!(
                                "Fonction Win32 inconnue ou non importée: {}",
                                fn_name
                            ))
                        }
                    };
                    if is_gui {
                        self.uses_gui = true;
                    }
                    let rest = &args[1..];
                    if rest.len() > 4 {
                        self.max_outgoing_args = self.max_outgoing_args.max(rest.len());
                    }
                    let mut arg_slots = Vec::with_capacity(rest.len());
                    for a in rest {
                        self.compile_expr(a)?;
                        let s = self.alloc_anon_slot();
                        self.emit_store_slot(s);
                        arg_slots.push(s);
                    }
                    for (i, s) in arg_slots.into_iter().enumerate() {
                        match i {
                            0 => {
                                self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+s]
                                self.emit_i32(s);
                            }
                            1 => {
                                self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+s]
                                self.emit_i32(s);
                            }
                            2 => {
                                self.emit(&[0x4C, 0x8B, 0x85]); // mov r8, [rbp+s]
                                self.emit_i32(s);
                            }
                            3 => {
                                self.emit(&[0x4C, 0x8B, 0x8D]); // mov r9, [rbp+s]
                                self.emit_i32(s);
                            }
                            _ => {
                                let rsp_off = 32i32 + ((i - 4) as i32) * 8;
                                self.emit(&[0x48, 0x8B, 0x85]); // mov rax, [rbp+s]
                                self.emit_i32(s);
                                self.emit(&[0x48, 0x89, 0x84, 0x24]); // mov [rsp+rsp_off], rax
                                self.emit_i32(rsp_off);
                            }
                        }
                    }
                    self.emit_call_iat(slot);
                    return Ok(());
                }
                // mem_alloc(n) -> VirtualAlloc(NULL, n, MEM_COMMIT|MEM_RESERVE, PAGE_READWRITE) zéro-rempli
                if name == "mem_alloc" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax (dwSize)
                    self.emit(&[0x31, 0xC9]); // xor ecx, ecx (lpAddress = NULL)
                    self.emit(&[0x41, 0xB8, 0x00, 0x30, 0x00, 0x00]); // mov r8d, 0x3000
                    self.emit(&[0x41, 0xB9, 0x04, 0x00, 0x00, 0x00]); // mov r9d, 0x04
                    self.emit_call_iat(IMP_VIRTUAL_ALLOC);
                    self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
                    self.emit_jmp_target(0x84, RelocTarget::PanicAlloc); // jz
                    return Ok(());
                }
                // mem_load64/32/8(ptr, offset) -> valeur
                if (name == "mem_load64" || name == "mem_load32" || name == "mem_load8")
                    && args.len() == 2
                {
                    self.compile_expr(&args[0])?;
                    let s_ptr = self.alloc_anon_slot();
                    self.emit_store_slot(s_ptr);
                    self.compile_expr(&args[1])?;
                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax (offset)
                    self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+s_ptr]
                    self.emit_i32(s_ptr);
                    match name.as_str() {
                        "mem_load64" => self.emit(&[0x48, 0x8B, 0x04, 0x11]), // mov rax, [rcx+rdx]
                        "mem_load32" => self.emit(&[0x8B, 0x04, 0x11]), // mov eax, [rcx+rdx]
                        _ => self.emit(&[0x0F, 0xB6, 0x04, 0x11]), // movzx eax, byte [rcx+rdx]
                    }
                    return Ok(());
                }
                // mem_store64/32/8(ptr, offset, valeur) -> 0
                if (name == "mem_store64" || name == "mem_store32" || name == "mem_store8")
                    && args.len() == 3
                {
                    self.compile_expr(&args[0])?;
                    let s_ptr = self.alloc_anon_slot();
                    self.emit_store_slot(s_ptr);
                    self.compile_expr(&args[1])?;
                    let s_off = self.alloc_anon_slot();
                    self.emit_store_slot(s_off);
                    self.compile_expr(&args[2])?; // rax = valeur
                    self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+s_off]
                    self.emit_i32(s_off);
                    self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+s_ptr]
                    self.emit_i32(s_ptr);
                    match name.as_str() {
                        "mem_store64" => self.emit(&[0x48, 0x89, 0x04, 0x11]), // mov [rcx+rdx], rax
                        "mem_store32" => self.emit(&[0x89, 0x04, 0x11]), // mov [rcx+rdx], eax
                        _ => self.emit(&[0x88, 0x04, 0x11]), // mov [rcx+rdx], al
                    }
                    self.emit(&[0x48, 0x31, 0xC0]); // xor rax, rax
                    return Ok(());
                }
                // fn_addr("nom") -> adresse native d'une fonction Kora (callbacks Win32)
                if name == "fn_addr" && args.len() == 1 {
                    let fn_name = match &args[0] {
                        Expr::Str(s, _) => s.clone(),
                        _ => return Err("fn_addr(...) attend un littéral de chaîne".to_string()),
                    };
                    if !self.fn_defs.contains_key(&fn_name) {
                        return Err(format!("fn_addr: fonction Kora inconnue: {}", fn_name));
                    }
                    self.emit(&[0x48, 0x8D, 0x05]); // lea rax, [rip+disp32]
                    let patch_offset = self.code.len();
                    self.emit_i32(0);
                    self.relocs.push(PendingReloc {
                        patch_offset,
                        next_insn_offset: self.code.len(),
                        target: RelocTarget::Fn(fn_name),
                    });
                    return Ok(());
                }
                // ptr_str(ptr) -> même valeur, typée Str (buffer alloué passé aux builtins chaîne/fichier)
                if name == "ptr_str" && args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    return Ok(());
                }

                // ---- FFI C portable : fonction declaree `extern "C"` ----
                if let Some(ext_idx) = self.externs.iter().position(|e| e.name == *name) {
                    return self.compile_extern_call(ext_idx, args);
                }

                // General inlining for small pure leaf helper functions
                if self.try_inline_call(name, args)? {
                    return Ok(());
                }

                // Evaluate arguments left-to-right into local slots so RSP stays 16-byte aligned!
                // Full Win64 ABI support: args 0..4 in rcx/rdx/r8/r9, args 4+ at [rsp+32+(i-4)*8].
                if args.len() > 4 {
                    self.max_outgoing_args = self.max_outgoing_args.max(args.len());
                }
                // Fast zero-spill path for 1-arg calls: evaluate straight into rcx!
                if args.len() == 1 {
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                    self.emit_call_rel(RelocTarget::Fn(name.clone()));
                    return Ok(());
                }
                // Fast zero-spill path for 2-arg calls:
                // - if arg[0] is pure and arg[1] has a Call, evaluate arg[1] FIRST into rdx (via rax),
                //   then pure arg[0] into rcx (zero stack spills even for ack(m-1, ack(m, n-1))!).
                if args.len() == 2 && !expr_has_call(&args[0]) && expr_is_pure_leaf(&args[0]) {
                    self.compile_expr(&args[1])?;
                    self.emit(&[0x48, 0x89, 0xC2]); // mov rdx, rax
                    // Check if arg[0] clobbers rdx (only if arg[0] contains div/mod/mul-magic)
                    if !expr_clobbers_rdx(&args[0]) {
                        self.compile_expr(&args[0])?;
                        self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                        self.emit_call_rel(RelocTarget::Fn(name.clone()));
                        return Ok(());
                    }
                    // If arg[0] might clobber rdx, spill rdx temporarily
                    let s1 = self.alloc_anon_slot();
                    self.emit(&[0x48, 0x89, 0x95]); // mov [rbp+s1], rdx
                    self.emit_i32(s1);
                    self.compile_expr(&args[0])?;
                    self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax
                    self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+s1]
                    self.emit_i32(s1);
                    self.emit_call_rel(RelocTarget::Fn(name.clone()));
                    return Ok(());
                }
                let mut arg_slots = Vec::with_capacity(args.len());
                for a in args {
                    self.compile_expr(a)?;
                    let s = self.alloc_anon_slot();
                    self.emit_store_slot(s);
                    arg_slots.push(s);
                }
                for (i, s) in arg_slots.into_iter().enumerate() {
                    match i {
                        0 => {
                            self.emit(&[0x48, 0x8B, 0x8D]); // mov rcx, [rbp+s]
                            self.emit_i32(s);
                        }
                        1 => {
                            self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+s]
                            self.emit_i32(s);
                        }
                        2 => {
                            self.emit(&[0x4C, 0x8B, 0x85]); // mov r8, [rbp+s]
                            self.emit_i32(s);
                        }
                        3 => {
                            self.emit(&[0x4C, 0x8B, 0x8D]); // mov r9, [rbp+s]
                            self.emit_i32(s);
                        }
                        _ => {
                            let rsp_off = 32i32 + ((i - 4) as i32) * 8;
                            self.emit(&[0x48, 0x8B, 0x85]); // mov rax, [rbp+s]
                            self.emit_i32(s);
                            self.emit(&[0x48, 0x89, 0x84, 0x24]); // mov [rsp+rsp_off], rax
                            self.emit_i32(rsp_off);
                        }
                    }
                }
                self.emit_call_rel(RelocTarget::Fn(name.clone()));
                Ok(())
            }
            Expr::Index { obj, index, .. } => {
                if let Expr::Var(arr_name, _) = obj.as_ref() {
                    let (arr_slot, _) = self
                        .locals
                        .get(arr_name)
                        .cloned()
                        .ok_or_else(|| format!("Tableau inconnu: {}", arr_name))?;
                    if let Expr::Var(idx_var, _) = index.as_ref() {
                        let already_checked = self.index_is_checked(arr_name, index);
                        if let Some(&ireg) = self.var_regs.get(idx_var).copied().as_ref() {
                            self.emit_load_arr_elem_checked_opt(arr_name, arr_slot, ireg, already_checked);
                        } else {
                            self.compile_expr(index)?;
                            self.emit_load_arr_elem_checked_opt(arr_name, arr_slot, 0, already_checked);
                        }
                        if !already_checked {
                            self.mark_index_checked(arr_name, index);
                        }
                        return Ok(());
                    }
                    self.compile_expr(index)?;
                    let skip = self.index_is_checked(arr_name, index);
                    self.emit_load_arr_elem_checked_opt(arr_name, arr_slot, 0, skip); // idx in rax
                    if !skip {
                        self.mark_index_checked(arr_name, index);
                    }
                    return Ok(());
                }
                Err("Indexation supportée uniquement sur variable vec en V0.1".to_string())
            }
            Expr::Cast { expr, ty, .. } => {
                let src_f = self.infer_expr_type(expr).is_float();
                let dst_f = ty.is_float();
                self.compile_expr(expr)?;
                if !src_f && dst_f {
                    self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                    self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]); // movq rax, xmm0
                } else if src_f && !dst_f && !matches!(ty, Type::Bool | Type::Str) {
                    self.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC0]); // movq xmm0, rax
                    self.emit(&[0xF2, 0x48, 0x0F, 0x2C, 0xC0]); // cvttsd2si rax, xmm0
                }
                Ok(())
            }
            Expr::EnumCtor { enum_name, .. } => {
                return Err(format!(
                    "enum `{}` : non supporte par le backend natif (utilisez `kora run`)",
                    enum_name
                ));
            }
            Expr::Interp { .. } => {
                return Err(
                    "chaine interpolee `\"a {x}\"` : non supporte par le backend natif (utilisez `kora run`)".to_string(),
                );
            }
            Expr::Lambda { .. } => {
                return Err(
                    "closure `|x| ...` : non supporté par le backend natif (utilisez `kora run`)".to_string(),
                );
            }
            Expr::Slice { .. } => {
                return Err(
                    "slice `v[a..b]` : non supporté par le backend natif (utilisez `kora run`)".to_string(),
                );
            }
            Expr::Tuple { .. } => {
                return Err(
                    "tuple `(a, b)` : non supporté par le backend natif (utilisez `kora run`)".to_string(),
                );
            }
            Expr::StructLit { struct_name, .. } => {
                return Err(format!(
                    "littéral de structure `{}` : non supporté par le backend natif (utilisez `kora run`)",
                    struct_name
                ));
            }
            Expr::Field { obj, field, .. } => {
                if let Expr::Var(name, _) = obj.as_ref() {
                    if field == "len" {
                        if let Some(&(_, _, len_slot)) = self.table_base_slots.get(name) {
                            self.emit_load_slot(len_slot);
                            return Ok(());
                        }
                        // vec[T].len : pinned length register or stack slot
                        if let Some(&lreg) = self.vec_len_regs.get(name) {
                            self.emit_mov_rax_from_reg(lreg);
                            return Ok(());
                        }
                        if let Some(&len_slot) = self.vec_len_slots.get(name) {
                            self.emit_load_slot(len_slot);
                            return Ok(());
                        }
                    }
                }
                if let Expr::Var(name, _) = obj.as_ref() {
                    if field == "len" {
                        // Unknown object for `.len`: keep returning 0 instead of failing.
                        self.emit(&[0x48, 0x31, 0xC0]);
                        return Ok(());
                    }
                    return Err(format!(
                        "accès au champ `{}.{}` : non supporté par le backend natif \
                         (les champs de structure/table ne sont gérés qu'en VM `kora run`)",
                        name, field
                    ));
                }
                Err(format!(
                    "accès au champ `.{}` : non supporté par le backend natif (utilisez la VM `kora run`)",
                    field
                ))
            }
            Expr::TableNew { .. } | Expr::VecNew { .. } => Ok(()),
        }
    }

    /// SSE2 helper: emits `prefix [REX] 0x0F opcode ModRM` for xmm_dst (reg), xmm_src (rm).
    fn emit_sse2_rr(&mut self, prefix: u8, opcode: u8, dst: u8, src: u8) {
        self.emit_u8(prefix);
        let r = (dst >> 3) & 1;
        let b = (src >> 3) & 1;
        if r != 0 || b != 0 {
            self.emit_u8(0x40 | (r << 2) | b);
        }
        self.emit(&[0x0F, opcode, 0xC0 | ((dst & 7) << 3) | (src & 7)]);
    }

    fn emit_movq_xmm_gpr(&mut self, xmm_dst: u8, gpr_src: u8) {
        let r = (xmm_dst >> 3) & 1;
        let b = (gpr_src >> 3) & 1;
        self.emit(&[0x66, 0x48 | (r << 2) | b, 0x0F, 0x6E, 0xC0 | ((xmm_dst & 7) << 3) | (gpr_src & 7)]);
    }

    fn emit_movq_gpr_xmm(&mut self, gpr_dst: u8, xmm_src: u8) {
        let r = (xmm_src >> 3) & 1;
        let b = (gpr_dst >> 3) & 1;
        self.emit(&[0x66, 0x48 | (r << 2) | b, 0x0F, 0x7E, 0xC0 | ((xmm_src & 7) << 3) | (gpr_dst & 7)]);
    }

    fn emit_cvtsi2sd_xmm_gpr(&mut self, xmm_dst: u8, gpr_src: u8) {
        let r = (xmm_dst >> 3) & 1;
        let b = (gpr_src >> 3) & 1;
        self.emit(&[0xF2, 0x48 | (r << 2) | b, 0x0F, 0x2A, 0xC0 | ((xmm_dst & 7) << 3) | (gpr_src & 7)]);
    }

    fn emit_movsd_xmm_rbp(&mut self, xmm_dst: u8, disp: i32) {
        self.emit_u8(0xF2);
        if xmm_dst >= 8 {
            self.emit_u8(0x44);
        }
        self.emit(&[0x0F, 0x10, 0x85 | ((xmm_dst & 7) << 3)]);
        self.emit_i32(disp);
    }

    fn emit_movsd_rbp_xmm(&mut self, disp: i32, xmm_src: u8) {
        self.emit_u8(0xF2);
        if xmm_src >= 8 {
            self.emit_u8(0x44);
        }
        self.emit(&[0x0F, 0x11, 0x85 | ((xmm_src & 7) << 3)]);
        self.emit_i32(disp);
    }

    fn emit_cvtsi2sd_xmm_rbp(&mut self, xmm_dst: u8, disp: i32) {
        let r = (xmm_dst >> 3) & 1;
        self.emit(&[0xF2, 0x48 | (r << 2), 0x0F, 0x2A, 0x85 | ((xmm_dst & 7) << 3)]);
        self.emit_i32(disp);
    }

    fn emit_movsd_xmm_indexed(&mut self, xmm_dst: u8, base_reg: u8, idx_reg: u8, need_disp0: bool) {
        self.emit_u8(0xF2);
        let r = (xmm_dst >> 3) & 1;
        let x = (idx_reg >> 3) & 1;
        let b = (base_reg >> 3) & 1;
        if r != 0 || x != 0 || b != 0 {
            self.emit_u8(0x40 | (r << 2) | (x << 1) | b);
        }
        let modrm = (if need_disp0 { 0x44 } else { 0x04 }) | ((xmm_dst & 7) << 3);
        let sib = 0xC0 | ((idx_reg & 7) << 3) | (base_reg & 7);
        self.emit(&[0x0F, 0x10, modrm, sib]);
        if need_disp0 {
            self.emit_u8(0x00);
        }
    }

    fn emit_sse2_binop(&mut self, op: BinOp, dst: u8, src: u8) {
        let opcode = match op {
            BinOp::Add => 0x58,
            BinOp::Sub => 0x5C,
            BinOp::Mul => 0x59,
            BinOp::Div => 0x5E,
            _ => unreachable!(),
        };
        self.emit_sse2_rr(0xF2, opcode, dst, src);
    }

    fn emit_ucomisd(&mut self, lhs: u8, rhs: u8) {
        self.emit_sse2_rr(0x66, 0x2E, lhs, rhs);
    }

    fn emit_jcc_f64_false_placeholder(&mut self, op: BinOp) -> usize {
        let cc: u8 = match op {
            BinOp::Eq => 0x85, // jne
            BinOp::Ne => 0x84, // je
            BinOp::Lt => 0x83, // jae
            BinOp::Le => 0x87, // ja
            BinOp::Gt => 0x86, // jbe
            BinOp::Ge => 0x82, // jb
            _ => unreachable!(),
        };
        self.emit_jcc_placeholder(cc)
    }

    /// Evaluates an `f64` (or `i64` promoted to `f64`) expression directly into `xmm(dst)`.
    /// Uses `xmm(dst+1)..xmm5` as register temps to eliminate stack spills and `movq xmm <-> rax`.
    /// Un argument doit-il être converti vers le type déclaré du paramètre ?
    /// Seule la conversion implicite `i64 -> f64` existe (élargissement).
    fn arg_needs_float_coercion(&self, f: &FnDef, args: &[Expr]) -> bool {
        f.params.len() == args.len()
            && f.params
                .iter()
                .zip(args.iter())
                .any(|(p, a)| p.ty.is_float() && !self.infer_expr_type(a).is_float())
    }

    /// Réécrit les arguments d'un appel en insérant `arg as f64` quand le paramètre
    /// déclaré est flottant et l'argument entier (même règle que la VM).
    fn coerce_call_args(&self, f: &FnDef, args: &[Expr]) -> Vec<Expr> {
        f.params
            .iter()
            .zip(args.iter())
            .map(|(p, a)| {
                if p.ty.is_float() && !self.infer_expr_type(a).is_float() {
                    Expr::Cast {
                        expr: Box::new(a.clone()),
                        ty: p.ty.clone(),
                        span: a.span(),
                    }
                } else {
                    a.clone()
                }
            })
            .collect()
    }

    fn compile_f64_to_xmm(&mut self, expr: &Expr, dst: u8) -> Result<(), String> {
        match expr {
            Expr::Float(f, _) => {
                if f.to_bits() == 0 {
                    self.emit_sse2_rr(0x66, 0x57, dst, dst); // xorpd xmm_dst, xmm_dst
                } else {
                    self.emit(&[0x48, 0xB9]); // movabs rcx, bits
                    self.emit_i64(f.to_bits() as i64);
                    self.emit_movq_xmm_gpr(dst, 1);
                }
                Ok(())
            }
            Expr::Int(v, _) => {
                if *v == 0 {
                    self.emit_sse2_rr(0x66, 0x57, dst, dst); // xorpd xmm_dst, xmm_dst
                } else {
                    self.emit(&[0x48, 0xB9]); // movabs rcx, (*v as f64).to_bits()
                    self.emit_i64((*v as f64).to_bits() as i64);
                    self.emit_movq_xmm_gpr(dst, 1);
                }
                Ok(())
            }
            Expr::Var(name, _) => {
                if !self.locals.contains_key(name) {
                    if let Some(&k) = self.const_ints.get(name) {
                        // Constante entiere utilisee dans un contexte f64 : conversion a la compilation.
                        if k == 0 {
                            self.emit_sse2_rr(0x66, 0x57, dst, dst); // xorpd xmm_dst, xmm_dst
                        } else {
                            self.emit(&[0x48, 0xB9]); // movabs rcx, (k as f64).to_bits()
                            self.emit_i64((k as f64).to_bits() as i64);
                            self.emit_movq_xmm_gpr(dst, 1);
                        }
                        return Ok(());
                    }
                }
                let (slot, ty) = self
                    .locals
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("Variable inconnue: {}", name))?;
                if let Some(&xreg) = self.var_xmm.get(name) {
                    if xreg != dst {
                        self.emit_sse2_rr(0x66, 0x28, dst, xreg); // movapd xmm_dst, xmm_xreg
                    }
                } else if let Some(&reg) = self.var_regs.get(name) {
                    if ty.is_float() {
                        self.emit_movq_xmm_gpr(dst, reg);
                    } else {
                        self.emit_cvtsi2sd_xmm_gpr(dst, reg);
                    }
                } else if ty.is_float() {
                    self.emit_movsd_xmm_rbp(dst, slot);
                } else {
                    self.emit_cvtsi2sd_xmm_rbp(dst, slot);
                }
                Ok(())
            }
            Expr::Unary { op: UnOp::Neg, rhs, .. } => {
                self.compile_f64_to_xmm(rhs, dst)?;
                let tmp = if dst < 5 { dst + 1 } else { 5 };
                self.emit(&[0x48, 0xB9]); // movabs rcx, -0.0
                self.emit_i64((-0.0_f64).to_bits() as i64);
                self.emit_movq_xmm_gpr(tmp, 1);
                self.emit_sse2_rr(0x66, 0x57, dst, tmp); // xorpd xmm_dst, xmm_tmp
                Ok(())
            }
            Expr::Cast { expr: inner, ty, .. } if ty.is_float() => {
                let inner_f = self.infer_expr_type(inner).is_float();
                if inner_f {
                    self.compile_f64_to_xmm(inner, dst)
                } else {
                    self.compile_expr(inner)?;
                    self.emit_cvtsi2sd_xmm_gpr(dst, 0);
                    Ok(())
                }
            }
            Expr::Index { obj, index, .. } => {
                if let Expr::Var(arr_name, _) = obj.as_ref() {
                    let (arr_slot, arr_ty) = self
                        .locals
                        .get(arr_name)
                        .cloned()
                        .ok_or_else(|| format!("Tableau inconnu: {}", arr_name))?;
                    let is_f_vec = matches!(arr_ty, Type::Array(ref inner) if inner.is_float());
                    if is_f_vec {
                        let idx_reg = if let Expr::Var(idx_var, _) = index.as_ref() {
                            let r = if let Some(&ireg) = self.var_regs.get(idx_var) {
                                ireg
                            } else {
                                self.compile_expr(index)?;
                                0u8
                            };
                            if !self.index_is_checked(arr_name, index) {
                                self.emit_bounds_check_reg(arr_name, r);
                                self.mark_index_checked(arr_name, index);
                            }
                            r
                        } else {
                            self.compile_expr(index)?; // idx in rax (0)
                            if !self.index_is_checked(arr_name, index) {
                                self.emit_bounds_check_reg(arr_name, 0);
                                self.mark_index_checked(arr_name, index);
                            }
                            0u8
                        };
                        let (base_reg, need_disp0) = if let Some(&br) = self.var_regs.get(arr_name) {
                            (br, (br & 7) == 5)
                        } else {
                            self.emit(&[0x48, 0x8B, 0x95]); // mov rdx, [rbp+arr_slot]
                            self.emit_i32(arr_slot);
                            (2u8, false)
                        };
                        self.emit_movsd_xmm_indexed(dst, base_reg, idx_reg, need_disp0);
                        return Ok(());
                    }
                }
                self.compile_expr(expr)?;
                self.emit_cvtsi2sd_xmm_gpr(dst, 0);
                Ok(())
            }
            Expr::Binary { op, lhs, rhs, .. }
                if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div)
                    && (self.infer_expr_type(lhs).is_float() || self.infer_expr_type(rhs).is_float()) =>
            {
                let can_eval_rhs_in_reg = !expr_has_call(rhs) && dst < 5;
                if can_eval_rhs_in_reg {
                    self.compile_f64_to_xmm(lhs, dst)?;
                    let tmp = dst + 1;
                    self.compile_f64_to_xmm(rhs, tmp)?;
                    self.emit_sse2_binop(*op, dst, tmp);
                } else {
                    self.compile_f64_to_xmm(lhs, dst)?;
                    let tmp_slot = self.alloc_anon_slot();
                    self.emit_movsd_rbp_xmm(tmp_slot, dst);
                    let rhs_reg = if dst < 5 { dst + 1 } else { 1 };
                    self.compile_f64_to_xmm(rhs, rhs_reg)?;
                    self.emit_movsd_xmm_rbp(dst, tmp_slot);
                    self.emit_sse2_binop(*op, dst, rhs_reg);
                }
                Ok(())
            }
            Expr::Call { name, args, .. } if name == "sqrt" && args.len() == 1 => {
                self.compile_f64_to_xmm(&args[0], dst)?;
                self.emit_sse2_rr(0xF2, 0x51, dst, dst); // sqrtsd xmm_dst, xmm_dst
                Ok(())
            }
            Expr::Call { name, args, .. } => {
                // Même conversion implicite i64 -> f64 des arguments que dans `compile_expr`.
                let coerced;
                let args: &[Expr] = match self.fn_defs.get(name) {
                    Some(f) if self.arg_needs_float_coercion(f, args) => {
                        coerced = self.coerce_call_args(f, args);
                        &coerced
                    }
                    _ => args.as_slice(),
                };
                if self.try_inline_call_xmm(name, args, dst)? {
                    return Ok(());
                }
                let is_f = self.infer_expr_type(expr).is_float();
                self.compile_expr(expr)?;
                if is_f {
                    self.emit_movq_xmm_gpr(dst, 0);
                } else {
                    self.emit_cvtsi2sd_xmm_gpr(dst, 0);
                }
                Ok(())
            }
            _ => {
                let is_f = self.infer_expr_type(expr).is_float();
                self.compile_expr(expr)?;
                if is_f {
                    self.emit_movq_xmm_gpr(dst, 0);
                } else {
                    self.emit_cvtsi2sd_xmm_gpr(dst, 0);
                }
                Ok(())
            }
        }
    }

    fn emit_setcc(&mut self, op: BinOp) {
        let cc: u8 = match op {
            BinOp::Eq => 0x94,
            BinOp::Ne => 0x95,
            BinOp::Lt => 0x9C,
            BinOp::Le => 0x9E,
            BinOp::Gt => 0x9F,
            BinOp::Ge => 0x9D,
            _ => unreachable!(),
        };
        self.emit(&[0x0F, cc, 0xC0]); // setcc al
        self.emit(&[0x48, 0x0F, 0xB6, 0xC0]); // movzx rax, al
    }

    /// Emits inverted jcc placeholder (jumps when comparison `op` is FALSE).
    fn emit_jcc_false_placeholder(&mut self, op: BinOp) -> usize {
        let cc: u8 = match op {
            BinOp::Eq => 0x85, // jne
            BinOp::Ne => 0x84, // je
            BinOp::Lt => 0x8D, // jge
            BinOp::Le => 0x8F, // jg
            BinOp::Gt => 0x8E, // jle
            BinOp::Ge => 0x8C, // jl
            _ => unreachable!(),
        };
        self.emit_jcc_placeholder(cc)
    }

    /// Direct-branch condition compilation: appends jump-patch offsets that are taken
    /// whenever `expr` evaluates to FALSE. Avoids `setcc/movzx/test` materialization and
    /// short-circuits `and` / `or` directly.
    fn compile_branch_if_false(&mut self, expr: &Expr, false_patches: &mut Vec<usize>) -> Result<(), String> {
        match expr {
            Expr::Binary { op: BinOp::And, lhs, rhs, .. } => {
                self.compile_branch_if_false(lhs, false_patches)?;
                self.compile_branch_if_false(rhs, false_patches)?;
                Ok(())
            }
            Expr::Binary { op: BinOp::Or, lhs, rhs, .. } => {
                let mut lhs_false = Vec::new();
                self.compile_branch_if_false(lhs, &mut lhs_false)?;
                let true_patch = self.emit_jmp_placeholder();
                let rhs_start = self.code.len();
                for p in lhs_false {
                    self.patch_rel32(p, rhs_start);
                }
                self.compile_branch_if_false(rhs, false_patches)?;
                let end = self.code.len();
                self.patch_rel32(true_patch, end);
                Ok(())
            }
            Expr::Binary { op, lhs, rhs, .. }
                if matches!(
                    op,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                ) && (self.infer_expr_type(lhs).is_float() || self.infer_expr_type(rhs).is_float()) =>
            {
                if !expr_has_call(rhs) {
                    self.compile_f64_to_xmm(lhs, 0)?;
                    self.compile_f64_to_xmm(rhs, 1)?;
                } else {
                    self.compile_f64_to_xmm(lhs, 0)?;
                    let tmp = self.alloc_anon_slot();
                    self.emit_movsd_rbp_xmm(tmp, 0);
                    self.compile_f64_to_xmm(rhs, 1)?;
                    self.emit_movsd_xmm_rbp(0, tmp);
                }
                self.emit_ucomisd(0, 1);
                false_patches.push(self.emit_jcc_f64_false_placeholder(*op));
                Ok(())
            }
            Expr::Binary { op, lhs, rhs, .. }
                if matches!(
                    op,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                ) && !self.infer_expr_type(lhs).is_float()
                    && !self.infer_expr_type(rhs).is_float()
                    && !matches!(self.infer_expr_type(lhs), Type::Str)
                    && !matches!(self.infer_expr_type(rhs), Type::Str) =>
            {
                // Fastest path: lhs is a pinned register and rhs is imm32
                if let (Expr::Var(lname, _), Expr::Int(imm, _)) = (lhs.as_ref(), rhs.as_ref()) {
                    if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 {
                        if let Some(&lreg) = self.var_regs.get(lname) {
                            self.emit_cmp_reg_imm32(lreg, *imm as i32);
                            false_patches.push(self.emit_jcc_false_placeholder(*op));
                            return Ok(());
                        }
                    }
                }
                // Fastest path: both lhs and rhs are pinned registers!
                if let (Expr::Var(lname, _), Expr::Var(rname, _)) = (lhs.as_ref(), rhs.as_ref()) {
                    if let (Some(&lreg), Some(&rreg)) = (self.var_regs.get(lname), self.var_regs.get(rname)) {
                        self.emit_cmp_reg_reg(lreg, rreg);
                        false_patches.push(self.emit_jcc_false_placeholder(*op));
                        return Ok(());
                    }
                }
                // Zero-spill path: lhs is pinned register, rhs computed into rax (e.g. `j < n - 1`)
                if let Expr::Var(lname, _) = lhs.as_ref() {
                    if let Some(&lreg) = self.var_regs.get(lname) {
                        self.compile_expr(rhs)?;
                        self.emit_cmp_reg_reg(lreg, 0); // cmp lreg, rax
                        false_patches.push(self.emit_jcc_false_placeholder(*op));
                        return Ok(());
                    }
                }
                if let Expr::Int(imm, _) = rhs.as_ref() {
                    if *imm >= i32::MIN as i64 && *imm <= i32::MAX as i64 {
                        self.compile_expr(lhs)?;
                        if *imm == 0 {
                            self.emit(&[0x48, 0x85, 0xC0]); // test rax, rax (faster for ==0/<0/>=0)
                        } else {
                            self.emit(&[0x48, 0x3D]); // cmp rax, imm32
                            self.emit_i32(*imm as i32);
                        }
                        false_patches.push(self.emit_jcc_false_placeholder(*op));
                        return Ok(());
                    }
                }
                if let Expr::Var(rname, _) = rhs.as_ref() {
                    if let Some((rslot, _)) = self.locals.get(rname).cloned() {
                        let rreg = self.var_regs.get(rname).copied();
                        self.compile_expr(lhs)?;
                        if let Some(r) = rreg {
                            self.emit_cmp_rax_reg(r);
                        } else {
                            self.emit(&[0x48, 0x3B, 0x85]); // cmp rax, [rbp+rslot]
                            self.emit_i32(rslot);
                        }
                        false_patches.push(self.emit_jcc_false_placeholder(*op));
                        return Ok(());
                    }
                }
                let lhs_slot = self.alloc_anon_slot();
                self.compile_expr(lhs)?;
                self.emit_store_slot(lhs_slot);
                self.compile_expr(rhs)?;
                self.emit(&[0x48, 0x89, 0xC1]); // mov rcx, rax (rhs)
                self.emit_load_slot(lhs_slot); // rax = lhs
                self.emit(&[0x48, 0x39, 0xC8]); // cmp rax, rcx
                false_patches.push(self.emit_jcc_false_placeholder(*op));
                Ok(())
            }
            _ => {
                self.compile_expr(expr)?;
                self.emit(&[0x48, 0x85, 0xC0]);
                false_patches.push(self.emit_jz_placeholder());
                Ok(())
            }
        }
    }

    /// Exact signed 64-bit division or modulo by constant `d >= 2` (non-power-of-two).
    /// Expects dividend `x` in `rax`; leaves quotient (or remainder) in `rax`.
    /// Clobbers `rcx`, `rdx`, `r8`.
    fn emit_div_mod_const(&mut self, d: i64, is_mod: bool) {
        let (magic, shift, add_x) = magic_s64(d);
        // Save x in r8
        self.emit(&[0x49, 0x89, 0xC0]); // mov r8, rax
        // movabs rcx, magic
        self.emit(&[0x48, 0xB9]);
        self.emit_i64(magic);
        // imul rcx  -> rdx:rax = x * magic (signed 128-bit)
        self.emit(&[0x48, 0xF7, 0xE9]);
        if add_x {
            // add rdx, r8
            self.emit(&[0x4C, 0x01, 0xC2]);
        }
        if shift > 0 {
            // sar rdx, shift
            self.emit(&[0x48, 0xC1, 0xFA, shift]);
        }
        // Adjust for negative quotient: q += (q >> 63)
        self.emit(&[0x48, 0x89, 0xD0]);       // mov rax, rdx
        self.emit(&[0x48, 0xC1, 0xE8, 0x3F]); // shr rax, 63
        self.emit(&[0x48, 0x01, 0xD0]);       // add rax, rdx  (rax = exact x / d)
        if is_mod {
            // rem = x - quot * d
            if d >= i32::MIN as i64 && d <= i32::MAX as i64 {
                self.emit(&[0x48, 0x69, 0xC8]); // imul rcx, rax, imm32
                self.emit_i32(d as i32);
            } else {
                self.emit(&[0x48, 0xB9]); // movabs rcx, d
                self.emit_i64(d);
                self.emit(&[0x48, 0x0F, 0xAF, 0xC8]); // imul rcx, rax
            }
            self.emit(&[0x4C, 0x89, 0xC0]); // mov rax, r8 (x)
            self.emit(&[0x48, 0x29, 0xC8]); // sub rax, rcx (x - quot * d)
        }
    }

    /// Direct-XMM inlining for pure leaf helpers returning `f64` (eliminates `movq rax, xmm0; movq xmm0, rax`).
    fn try_inline_call_xmm(&mut self, name: &str, args: &[Expr], dst: u8) -> Result<bool, String> {
        if name == self.current_fn_name {
            return Ok(false);
        }
        let Some(f) = self.fn_defs.get(name).copied() else {
            return Ok(false);
        };
        if !f.effects.is_empty()
            || !f.requires.is_empty()
            || f.params.iter().any(|p| matches!(p.ty, Type::Array(_) | Type::Table(_)))
            || f.params.len() != args.len()
            || f.body.is_empty()
            || f.body.len() > 8
            || !f.ret_ty.is_float()
            || !stmts_are_inlineable_pure_leaf(&f.body)
        {
            return Ok(false);
        }
        // Only direct-XMM inline if the only Return is the final statement.
        let last_idx = f.body.len() - 1;
        let ret_expr = match &f.body[last_idx] {
            Stmt::Return { value: Some(e), .. } => e,
            _ => return Ok(false),
        };
        if f.body[..last_idx].iter().any(|s| matches!(s, Stmt::Return { .. } | Stmt::If { .. })) {
            return Ok(false);
        }

        let mut new_locals: HashMap<String, (i32, Type)> = HashMap::new();
        let mut new_var_regs: HashMap<String, u8> = HashMap::new();
        let mut new_var_xmm: HashMap<String, u8> = HashMap::new();
        for (p, a) in f.params.iter().zip(args.iter()) {
            let can_forward = matches!(a, Expr::Var(v, _) if self.locals.contains_key(v) && !stmts_assign_var(&f.body, &p.name));
            if can_forward {
                if let Expr::Var(v, _) = a {
                    let (slot, _) = self.locals[v].clone();
                    new_locals.insert(p.name.clone(), (slot, p.ty.clone()));
                    if let Some(&xr) = self.var_xmm.get(v) {
                        new_var_xmm.insert(p.name.clone(), xr);
                    } else if let Some(&r) = self.var_regs.get(v) {
                        new_var_regs.insert(p.name.clone(), r);
                    }
                    continue;
                }
            }
            self.compile_expr(a)?;
            let slot = self.alloc_anon_slot();
            self.emit_store_slot(slot);
            new_locals.insert(p.name.clone(), (slot, p.ty.clone()));
        }

        if self.inline_depth == 0 {
            let mut next_scratch = 10u8;
            for s in &f.body[..last_idx] {
                if next_scratch > 11 {
                    break;
                }
                if let Stmt::Let { name, ty, value, .. } = s {
                    let is_f = ty.as_ref().map(|t| t.is_float()).unwrap_or(false)
                        || matches!(value, Expr::Float(_, _) | Expr::Cast { ty: Type::F64, .. });
                    if !is_f && !new_var_regs.contains_key(name) && !new_var_xmm.contains_key(name) {
                        new_var_regs.insert(name.clone(), next_scratch);
                        next_scratch += 1;
                    }
                }
            }
        }

        let saved_locals = std::mem::replace(&mut self.locals, new_locals);
        let saved_var_regs = std::mem::replace(&mut self.var_regs, new_var_regs);
        let saved_var_xmm = std::mem::replace(&mut self.var_xmm, new_var_xmm);
        // Les constantes connues du code appelant ne doivent pas masquer les parametres ou
        // variables locales de la fonction inlinee (homonymie).
        let saved_const_ints = self.const_ints.clone();
        {
            let mut refs_tmp: HashMap<String, usize> = HashMap::new();
            let mut decls_tmp: HashMap<String, usize> = HashMap::new();
            collect_var_stats_depth(&f.body, &mut refs_tmp, &mut decls_tmp, 1);
            for p in &f.params {
                self.const_ints.remove(&p.name);
            }
            for dname in decls_tmp.keys() {
                self.const_ints.remove(dname);
            }
        }
        self.inline_depth += 1;
        for s in &f.body[..last_idx] {
            self.compile_stmt(s)?;
        }
        self.compile_f64_to_xmm(ret_expr, dst)?;
        self.inline_depth -= 1;
        self.locals = saved_locals;
        self.var_regs = saved_var_regs;
        self.var_xmm = saved_var_xmm;
        self.const_ints = saved_const_ints;
        Ok(true)
    }

    fn try_inline_call(&mut self, name: &str, args: &[Expr]) -> Result<bool, String> {
        if name == self.current_fn_name {
            return Ok(false);
        }
        let Some(f) = self.fn_defs.get(name).copied() else {
            return Ok(false);
        };
        if !f.effects.is_empty()
            || !f.requires.is_empty()
            || f.params.iter().any(|p| matches!(p.ty, Type::Array(_) | Type::Table(_)))
            || f.params.len() != args.len()
            || f.body.len() > 8
            || !stmts_are_inlineable_pure_leaf(&f.body)
        {
            return Ok(false);
        }

        // Evaluate arguments; for read-only Expr::Var args, forward directly (zero copy!)
        let mut new_locals: HashMap<String, (i32, Type)> = HashMap::new();
        let mut new_var_regs: HashMap<String, u8> = HashMap::new();
        let mut new_var_xmm: HashMap<String, u8> = HashMap::new();
        for (p, a) in f.params.iter().zip(args.iter()) {
            let can_forward = matches!(a, Expr::Var(v, _) if self.locals.contains_key(v) && !stmts_assign_var(&f.body, &p.name));
            if can_forward {
                if let Expr::Var(v, _) = a {
                    let (slot, _) = self.locals[v].clone();
                    new_locals.insert(p.name.clone(), (slot, p.ty.clone()));
                    if let Some(&xr) = self.var_xmm.get(v) {
                        new_var_xmm.insert(p.name.clone(), xr);
                    } else if let Some(&r) = self.var_regs.get(v) {
                        new_var_regs.insert(p.name.clone(), r);
                    }
                    continue;
                }
            }
            self.compile_expr(a)?;
            let slot = self.alloc_anon_slot();
            self.emit_store_slot(slot);
            new_locals.insert(p.name.clone(), (slot, p.ty.clone()));
        }

        // Pre-pin up to 2 pure non-float `let` locals inside top-level inlined leaf helpers
        // into scratch GPRs r10 (10) / r11 (11) to eliminate stack spill/reload in hot loops (e.g. eval_a!).
        if self.inline_depth == 0 {
            let mut next_scratch = 10u8;
            for s in &f.body {
                if next_scratch > 11 {
                    break;
                }
                if let Stmt::Let { name, ty, value, .. } = s {
                    let is_f = ty.as_ref().map(|t| t.is_float()).unwrap_or(false)
                        || matches!(value, Expr::Float(_, _) | Expr::Cast { ty: Type::F64, .. });
                    if !is_f
                        && !new_var_regs.contains_key(name)
                        && !new_var_xmm.contains_key(name)
                    {
                        new_var_regs.insert(name.clone(), next_scratch);
                        next_scratch += 1;
                    }
                }
            }
        }

        let saved_locals = std::mem::replace(&mut self.locals, new_locals);
        let saved_var_regs = std::mem::replace(&mut self.var_regs, new_var_regs);
        let saved_var_xmm = std::mem::replace(&mut self.var_xmm, new_var_xmm);
        // Les constantes connues du code appelant ne doivent pas masquer les parametres ou
        // variables locales de la fonction inlinee (homonymie).
        let saved_const_ints = self.const_ints.clone();
        {
            let mut refs_tmp: HashMap<String, usize> = HashMap::new();
            let mut decls_tmp: HashMap<String, usize> = HashMap::new();
            collect_var_stats_depth(&f.body, &mut refs_tmp, &mut decls_tmp, 1);
            for p in &f.params {
                self.const_ints.remove(&p.name);
            }
            for dname in decls_tmp.keys() {
                self.const_ints.remove(dname);
            }
        }
        let saved_epilogue = std::mem::take(&mut self.epilogue_patches);
        self.inline_depth += 1;
        let last_idx = f.body.len().saturating_sub(1);
        for (idx, s) in f.body.iter().enumerate() {
            if idx == last_idx {
                if let Stmt::Return { value: Some(e), .. } = s {
                    self.compile_expr(e)?;
                    // Retour d'un entier depuis une fonction inlinée `-> f64`.
                    if f.ret_ty.is_float() && !self.infer_expr_type(e).is_float() {
                        self.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                        self.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]); // movq rax, xmm0
                    }
                    continue;
                }
            }
            self.compile_stmt(s)?;
        }
        self.inline_depth -= 1;
        let inline_end = self.code.len();
        let inline_epilogues = std::mem::replace(&mut self.epilogue_patches, saved_epilogue);
        for p in inline_epilogues {
            self.patch_rel32(p, inline_end);
        }
        self.locals = saved_locals;
        self.var_regs = saved_var_regs;
        self.var_xmm = saved_var_xmm;
        self.const_ints = saved_const_ints;
        Ok(true)
    }

    /// Résout et applique toutes les relocations 32 bits RIP-relatives du code.
    /// Partagé entre PE (`text_base = TEXT_RVA`, `rdata_rva` = RVA de `.rdata`) et
    /// ELF (`text_base = ELF_TEXT_VADDR`, `rdata_rva` = adresse virtuelle de `.rdata`).
    fn apply_relocs(
        &mut self,
        text_base: usize,
        rdata_rva: usize,
        slot_iat: &[usize],
        str_pool_off: usize,
        bss_rva: usize,
    ) -> Result<(), String> {
        let relocs = self.relocs.clone();
        for r in relocs {
            let next_rva = text_base + r.next_insn_offset;
            let target_rva = match r.target {
                RelocTarget::IatSlot(slot) => rdata_rva + slot_iat[slot],
                RelocTarget::StrData(off) => rdata_rva + str_pool_off + off,
                RelocTarget::BssOff(off) => bss_rva + off,
                RelocTarget::FlushStdoutHelper => text_base + self.flush_stdout_offset,
                RelocTarget::PrintStrHelper => text_base + self.print_str_offset,
                RelocTarget::PrintI64Helper => text_base + self.print_i64_offset,
                RelocTarget::PrintF64Helper => text_base + self.print_f64_offset,
                RelocTarget::ArgCountHelper => text_base + self.arg_count_offset,
                RelocTarget::ArgIntHelper => text_base + self.arg_int_offset,
                RelocTarget::ArgStrHelper => text_base + self.arg_str_offset,
                RelocTarget::StrLenHelper => text_base + self.str_len_offset,
                RelocTarget::StrEqHelper => text_base + self.str_eq_offset,
                RelocTarget::StrConcatHelper => text_base + self.str_concat_offset,
                RelocTarget::StrContainsHelper => text_base + self.str_contains_offset,
                RelocTarget::StrSliceHelper => text_base + self.str_slice_offset,
                RelocTarget::StrToIntHelper => text_base + self.str_to_int_offset,
                RelocTarget::IntToStrHelper => text_base + self.int_to_str_offset,
                RelocTarget::PrintCstrHelper => text_base + self.print_cstr_offset,
                RelocTarget::FileExistsHelper => text_base + self.file_exists_offset,
                RelocTarget::DeleteFileHelper => text_base + self.delete_file_offset,
                RelocTarget::EnvGetHelper => text_base + self.env_get_offset,
                RelocTarget::InputHelper => text_base + self.input_offset,
                RelocTarget::ReadFileHelper => text_base + self.read_file_offset,
                RelocTarget::WriteFileHelper => text_base + self.write_file_offset,
                RelocTarget::ExpF64Helper => text_base + self.exp_f64_offset,
                RelocTarget::LnF64Helper => text_base + self.ln_f64_offset,
                RelocTarget::PowF64Helper => text_base + self.pow_f64_offset,
                RelocTarget::FloorF64Helper => text_base + self.floor_f64_offset,
                RelocTarget::SinF64Helper => text_base + self.sin_f64_offset,
                RelocTarget::CosF64Helper => text_base + self.cos_f64_offset,
                RelocTarget::StrCmpHelper => text_base + self.str_cmp_offset,
                RelocTarget::StrFindHelper => text_base + self.str_find_offset,
                RelocTarget::StrStartsHelper => text_base + self.str_starts_offset,
                RelocTarget::StrEndsHelper => text_base + self.str_ends_offset,
                RelocTarget::StrUpperHelper => text_base + self.str_upper_offset,
                RelocTarget::StrLowerHelper => text_base + self.str_lower_offset,
                RelocTarget::StrTrimHelper => text_base + self.str_trim_offset,
                RelocTarget::StrRepeatHelper => text_base + self.str_repeat_offset,
                RelocTarget::StrCharHelper => text_base + self.str_char_offset,
                RelocTarget::StrCodeHelper => text_base + self.str_code_offset,
                RelocTarget::StrFromCodeHelper => text_base + self.str_from_code_offset,
                RelocTarget::PanicOob => text_base + self.panic_oob_offset,
                RelocTarget::PanicDiv0 => text_base + self.panic_div0_offset,
                RelocTarget::PanicAlloc => text_base + self.panic_alloc_offset,
                RelocTarget::PanicRequires => text_base + self.panic_requires_offset,
                RelocTarget::PanicStackOverflow => text_base + self.panic_stack_offset,
                RelocTarget::CodeOffset(off) => text_base + off,
                RelocTarget::Fn(name) => {
                    let off = *self
                        .fn_offsets
                        .get(&name)
                        .ok_or_else(|| format!("Symbole natif introuvable: {}", name))?;
                    text_base + off
                }
            };
            let disp = (target_rva as i64 - next_rva as i64) as i32;
            self.code[r.patch_offset..r.patch_offset + 4].copy_from_slice(&disp.to_le_bytes());
        }
        Ok(())
    }

    /// Construit l'exécutable ELF64 x86-64 (Linux) : code + shims syscall en fin de
    /// code, IAT émulée en `.rdata` (46 adresses absolues : shims kernel32 ou stub
    /// de repli pour les slots GUI), pool de chaînes, puis `.bss` en mémoire.
    fn build_elf(mut self) -> Result<Vec<u8>, String> {
        use crate::elf_linux::*;
        let shims = append_shims(&mut self.code);
        for &(patch_offset, bss_off) in &shims.bss_fixups {
            self.relocs.push(PendingReloc {
                patch_offset,
                next_insn_offset: patch_offset + 4,
                target: RelocTarget::BssOff(bss_off),
            });
        }
        let next = self.externs.len();
        let text_base = ELF_TEXT_VADDR as usize;

        if next == 0 {
            // ---- ELF statique zero-libc (inchange : un seul PT_LOAD, ni libc ni ld.so)
            let text_vsize = self.code.len();
            let rdata_off = align_up(text_vsize, 16);
            let rdata_vaddr = text_base + rdata_off;
            let iat_bytes = TOTAL_IMPORTS * 8;
            let str_pool_off = iat_bytes;
            let rdata_len = iat_bytes + self.str_pool.len();
            let bss_vaddr = rdata_vaddr + align_up(rdata_len.max(1), 16);

            let mut iat = vec![0u64; TOTAL_IMPORTS];
            for (slot, entry) in iat.iter_mut().enumerate() {
                let off = if slot < shims.slot_offsets.len() {
                    shims.slot_offsets[slot]
                } else {
                    shims.fallback_offset
                };
                *entry = ELF_TEXT_VADDR + off as u64;
            }
            // IAT ELF : une entree de 8 octets par slot, a l'offset `slot * 8` de `.rdata`.
            let slot_iat: Vec<usize> = (0..TOTAL_IMPORTS).map(|i| i * 8).collect();
            self.apply_relocs(text_base, rdata_vaddr, &slot_iat, str_pool_off, bss_vaddr)?;
            let mut out = build_elf(&self.code, &iat, &self.str_pool, LINUX_BSS_SIZE);
            if self.debug {
                let file_rdata_off = ELF_TEXT_OFF + rdata_off;
                let dbg = ElfDebug {
                    file: &self.debug_file,
                    funcs: &self.fn_ranges,
                    lines: &self.line_entries,
                };
                out = append_debug_sections(
                    &out,
                    ELF_TEXT_VADDR,
                    ELF_TEXT_OFF,
                    text_vsize,
                    rdata_vaddr as u64,
                    file_rdata_off,
                    rdata_len,
                    bss_vaddr as u64,
                    LINUX_BSS_SIZE,
                    &dbg,
                );
            }
            return Ok(out);
        }

        // ---- ELF dynamique (extern "C") ----
        // GOT : dyn_names[0] = "exit" (utilise par le slot 0), dyn_names[1..] = externs.
        // Chaque slot extern de l'IAT pointe sur un trampoline ABI Win64 -> SysV qui saute
        // vers l'emplacement GOT correspondant, rempli par ld.so (R_X86_64_GLOB_DAT).
        let mut dyn_names: Vec<String> = Vec::with_capacity(next + 1);
        dyn_names.push("exit".to_string());
        for ex in &self.externs {
            dyn_names.push(ex.name.clone());
        }
        let mut tramp_fixups: Vec<(usize, usize)> = Vec::new(); // (offset du disp32, index GOT)
        let mut extern_tramp_offs: Vec<usize> = Vec::with_capacity(next);

        // Trampoline de sortie : mov edi, ecx ; jmp [rip+disp32] -> libc exit (vide les tampons stdio)
        let exit_tramp_off = self.code.len();
        self.emit(&[0x89, 0xCF]);
        self.emit(&[0xFF, 0x25]);
        tramp_fixups.push((self.code.len(), 0));
        self.emit_i32(0);

        let extern_nparams: Vec<usize> = self.externs.iter().map(|e| e.nparams).collect();
        for (i, &nparams) in extern_nparams.iter().enumerate() {
            extern_tramp_offs.push(self.code.len());
            emit_abi_trampoline(&mut self.code, nparams);
            self.emit(&[0xFF, 0x25]); // jmp qword ptr [rip+disp32]
            tramp_fixups.push((self.code.len(), i + 1));
            self.emit_i32(0);
        }

        let text_vsize = self.code.len();
        let rdata_off = align_up(text_vsize, 16);
        let rdata_vaddr = text_base + rdata_off;
        let nslots = TOTAL_IMPORTS + next;
        let iat_bytes = nslots * 8;
        let got_bytes = dyn_names.len() * 8;
        let str_pool_off = iat_bytes + got_bytes;
        let rdata_len = str_pool_off + self.str_pool.len();
        let bss_vaddr = rdata_vaddr + align_up(rdata_len.max(1), 16);

        // Patch des trampolines : cible = GOT[k] dans .rdata (meme image, base annulee).
        for &(disp_off, got_idx) in &tramp_fixups {
            let next_insn = disp_off + 4;
            let target = rdata_off + iat_bytes + got_idx * 8;
            let disp = (target as i64 - next_insn as i64) as i32;
            self.code[disp_off..disp_off + 4].copy_from_slice(&disp.to_le_bytes());
        }

        let mut iat = vec![0u64; nslots];
        for (slot, entry) in iat.iter_mut().enumerate() {
            if slot == 0 {
                *entry = ELF_TEXT_VADDR + exit_tramp_off as u64;
            } else if slot < TOTAL_IMPORTS {
                let off = if slot < shims.slot_offsets.len() {
                    shims.slot_offsets[slot]
                } else {
                    shims.fallback_offset
                };
                *entry = ELF_TEXT_VADDR + off as u64;
            } else {
                *entry = ELF_TEXT_VADDR + extern_tramp_offs[slot - TOTAL_IMPORTS] as u64;
            }
        }
        let slot_iat: Vec<usize> = (0..nslots).map(|i| i * 8).collect();
        self.apply_relocs(text_base, rdata_vaddr, &slot_iat, str_pool_off, bss_vaddr)?;
        let mut out = build_elf_dynamic(
            &self.code,
            &iat,
            &self.str_pool,
            LINUX_BSS_SIZE,
            iat_bytes,
            &dyn_names,
        );
        if self.debug {
            let file_rdata_off = ELF_TEXT_OFF + rdata_off;
            let dbg = ElfDebug {
                file: &self.debug_file,
                funcs: &self.fn_ranges,
                lines: &self.line_entries,
            };
            out = append_debug_sections(
                &out,
                ELF_TEXT_VADDR,
                ELF_TEXT_OFF,
                text_vsize,
                rdata_vaddr as u64,
                file_rdata_off,
                rdata_len,
                bss_vaddr as u64,
                LINUX_BSS_SIZE,
                &dbg,
            );
        }
        Ok(out)
    }

    fn build_pe(mut self) -> Result<Vec<u8>, String> {
        let text_raw_off = FILE_ALIGN;
        let text_vsize = self.code.len();
        let text_rsize = align_up(text_vsize.max(1), FILE_ALIGN);
        let rdata_rva = TEXT_RVA + align_up(text_vsize.max(1), SECT_ALIGN);
        let rdata_raw_off = text_raw_off + text_rsize;

        // Build `.rdata` (table d'imports) :
        // [IDT: un descripteur de 20 octets par DLL utilisée + terminateur nul]
        // [ILT des DLL utilisées | IAT des DLL utilisées]
        // [noms de DLL + table Hint/Name] puis pool de chaînes du programme.
        // Seules les DLL/fonctions réellement référencées par le code sont émises
        // (un programme console n'importe que kernel32, comme avant l'ajout du FFI).
        // kernel32 est toujours présente (le stub d'entrée appelle ExitProcess).
        let dlls: [(&[u8], &[&str], usize, bool); 4] = [
            (b"kernel32.dll\0", &KERNEL32_IMPORTS, 0, true),
            (b"user32.dll\0", &USER32_IMPORTS, USER32_SLOT0, false),
            (b"gdi32.dll\0", &GDI32_IMPORTS, GDI32_SLOT0, false),
            (b"comdlg32.dll\0", &COMDLG32_IMPORTS, COMDLG32_SLOT0, false),
        ];
        let mut active: Vec<(&[u8], Vec<(usize, String)>)> = Vec::new();
        for (dll_name, names, slot0, always) in dlls.iter() {
            let used: Vec<(usize, String)> = names
                .iter()
                .enumerate()
                .filter(|(i, _)| self.used_imports[slot0 + i])
                .map(|(i, n)| (slot0 + i, n.to_string()))
                .collect();
            if *always || !used.is_empty() {
                active.push((*dll_name, used));
            }
        }
        // Fonctions `extern "C"` : slot logique TOTAL_IMPORTS + i ; un descripteur d'import
        // par DLL citee (les DLL deja utilisees par win(...) gardent leur descripteur).
        let mut ext_dll_names: Vec<Vec<u8>> = Vec::new();
        let mut ext_groups: Vec<(usize, Vec<(usize, String)>)> = Vec::new();
        for (i, ex) in self.externs.iter().enumerate() {
            if !self.used_imports[TOTAL_IMPORTS + i] {
                continue;
            }
            let dll_z = format!("{}\0", ex.dll).into_bytes();
            let g = match ext_dll_names.iter().position(|b| *b == dll_z) {
                Some(g) => g,
                None => {
                    ext_dll_names.push(dll_z);
                    ext_groups.push((ext_dll_names.len() - 1, Vec::new()));
                    ext_dll_names.len() - 1
                }
            };
            ext_groups[g].1.push((TOTAL_IMPORTS + i, ex.name.clone()));
        }
        for (g, used) in ext_groups {
            active.push((ext_dll_names[g].as_slice(), used));
        }

        let mut rdata: Vec<u8> = Vec::with_capacity(2048);
        let idt_off = 0usize;
        let idt_size = (active.len() + 1) * 20; // IMAGE_IMPORT_DESCRIPTOR = 20 octets
        let total_thunks: usize = active.iter().map(|(_, used)| (used.len() + 1) * 8).sum();
        let ilt_base = idt_size;
        let iat_off = ilt_base + total_thunks;
        rdata.resize(iat_off + total_thunks, 0);

        let mut slot_iat = vec![0usize; TOTAL_IMPORTS + self.externs.len()]; // slot logique -> offset IAT dans .rdata
        let mut ilt_cursor = ilt_base;
        let mut iat_cursor = iat_off;
        let mut desc_off = idt_off;
        for (dll_name, used) in active.iter() {
            let ilt_off = ilt_cursor;
            let dll_iat_off = iat_cursor;
            let thunks_len = (used.len() + 1) * 8;

            let dll_name_off = rdata.len();
            rdata.extend_from_slice(dll_name);
            if rdata.len() % 2 != 0 {
                rdata.push(0);
            }

            let mut hint_rvas = Vec::new();
            for (i, (slot, name)) in used.iter().enumerate() {
                let entry_off = rdata.len();
                rdata.extend_from_slice(&0u16.to_le_bytes()); // Hint = 0
                rdata.extend_from_slice(name.as_bytes());
                rdata.push(0);
                if rdata.len() % 2 != 0 {
                    rdata.push(0);
                }
                hint_rvas.push((rdata_rva + entry_off) as u64);
                slot_iat[*slot] = dll_iat_off + i * 8;
            }

            // Fill ILT and IAT for this DLL
            for (i, &hrva) in hint_rvas.iter().enumerate() {
                let b = hrva.to_le_bytes();
                rdata[ilt_off + i * 8..ilt_off + i * 8 + 8].copy_from_slice(&b);
                rdata[dll_iat_off + i * 8..dll_iat_off + i * 8 + 8].copy_from_slice(&b);
            }

            // Import Directory entry for this DLL
            let desc = [
                (rdata_rva + ilt_off) as u32,      // OriginalFirstThunk
                0u32,                              // TimeDateStamp
                0u32,                              // ForwarderChain
                (rdata_rva + dll_name_off) as u32, // Name
                (rdata_rva + dll_iat_off) as u32,  // FirstThunk (IAT)
            ];
            for (i, v) in desc.iter().enumerate() {
                rdata[desc_off + i * 4..desc_off + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
            desc_off += 20;
            ilt_cursor += thunks_len;
            iat_cursor += thunks_len;
        }
        let thunks_len = total_thunks;

        let str_pool_off = rdata.len();
        rdata.extend_from_slice(&self.str_pool);

        let rdata_vsize = rdata.len();
        let rdata_rsize = align_up(rdata_vsize.max(1), FILE_ALIGN);
        let bss_rva = rdata_rva + align_up(rdata_vsize.max(1), SECT_ALIGN);
        let bss_vsize = BSS_TOTAL_SIZE;
        let size_of_image = bss_rva + align_up(bss_vsize, SECT_ALIGN);

        // Apply all relocations inside `.text` (now that bss_rva is known)
        self.apply_relocs(TEXT_RVA, rdata_rva, &slot_iat, str_pool_off, bss_rva)?;

        // Build complete PE32+ file buffer
        let total_file_size = rdata_raw_off + rdata_rsize;
        let mut pe = vec![0u8; total_file_size];

        // DOS Header
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());

        // PE Signature
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");

        // COFF Header (0x84..0x98)
        let coff = 0x84;
        pe[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes()); // Machine: AMD64
        pe[coff + 2..coff + 4].copy_from_slice(&3u16.to_le_bytes()); // NumberOfSections: 3 (.text, .rdata, .bss)
        pe[coff + 16..coff + 18].copy_from_slice(&0x00F0u16.to_le_bytes()); // SizeOfOptionalHeader
        pe[coff + 18..coff + 20].copy_from_slice(&0x0022u16.to_le_bytes()); // EXECUTABLE_IMAGE | LARGE_ADDRESS_AWARE

        // Optional Header PE32+ (0x98..0x188)
        let opt = 0x98;
        pe[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes()); // PE32+
        pe[opt + 2] = 14; // Linker major
        pe[opt + 4..opt + 8].copy_from_slice(&(text_rsize as u32).to_le_bytes()); // SizeOfCode
        pe[opt + 8..opt + 12].copy_from_slice(&(rdata_rsize as u32).to_le_bytes()); // SizeOfInitializedData
        pe[opt + 16..opt + 20].copy_from_slice(&(TEXT_RVA as u32).to_le_bytes()); // AddressOfEntryPoint
        pe[opt + 20..opt + 24].copy_from_slice(&(TEXT_RVA as u32).to_le_bytes()); // BaseOfCode
        pe[opt + 24..opt + 32].copy_from_slice(&IMAGE_BASE.to_le_bytes()); // ImageBase
        pe[opt + 32..opt + 36].copy_from_slice(&(SECT_ALIGN as u32).to_le_bytes()); // SectionAlignment
        pe[opt + 36..opt + 40].copy_from_slice(&(FILE_ALIGN as u32).to_le_bytes()); // FileAlignment
        pe[opt + 40..opt + 42].copy_from_slice(&6u16.to_le_bytes()); // MajorOSVersion
        pe[opt + 48..opt + 50].copy_from_slice(&6u16.to_le_bytes()); // MajorSubsystemVersion
        pe[opt + 56..opt + 60].copy_from_slice(&(size_of_image as u32).to_le_bytes()); // SizeOfImage
        pe[opt + 60..opt + 64].copy_from_slice(&(FILE_ALIGN as u32).to_le_bytes()); // SizeOfHeaders
        let subsystem: u16 = if self.uses_gui { 2 } else { 3 };
        pe[opt + 68..opt + 70].copy_from_slice(&subsystem.to_le_bytes()); // Subsystem: 2=WINDOWS (GUI), 3=CUI (Console)
        // DllCharacteristics : NX_COMPAT (0x0100). Pas de DYNAMICBASE : ET_EXEC / ImageBase fixe
        // assumé (aucune relocation), documenté dans SECURITY.md.
        pe[opt + 70..opt + 72].copy_from_slice(&0x0100u16.to_le_bytes());
        pe[opt + 72..opt + 80].copy_from_slice(&0x0010_0000u64.to_le_bytes()); // SizeOfStackReserve
        pe[opt + 80..opt + 88].copy_from_slice(&0x0000_1000u64.to_le_bytes()); // SizeOfStackCommit
        pe[opt + 88..opt + 96].copy_from_slice(&0x0010_0000u64.to_le_bytes()); // SizeOfHeapReserve
        pe[opt + 96..opt + 104].copy_from_slice(&0x0000_1000u64.to_le_bytes()); // SizeOfHeapCommit
        pe[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes

        // DataDirectory[1]: Import Table
        let dd1 = opt + 112 + 8;
        pe[dd1..dd1 + 4].copy_from_slice(&((rdata_rva + idt_off) as u32).to_le_bytes());
        pe[dd1 + 4..dd1 + 8].copy_from_slice(&(idt_size as u32).to_le_bytes());

        // DataDirectory[12]: IAT
        let dd12 = opt + 112 + 12 * 8;
        pe[dd12..dd12 + 4].copy_from_slice(&((rdata_rva + iat_off) as u32).to_le_bytes());
        pe[dd12 + 4..dd12 + 8].copy_from_slice(&(thunks_len as u32).to_le_bytes());

        // Section Header 1: `.text` (0x188..0x1B0)
        let s1 = 0x188;
        pe[s1..s1 + 5].copy_from_slice(b".text");
        pe[s1 + 8..s1 + 12].copy_from_slice(&(text_vsize as u32).to_le_bytes());
        pe[s1 + 12..s1 + 16].copy_from_slice(&(TEXT_RVA as u32).to_le_bytes());
        pe[s1 + 16..s1 + 20].copy_from_slice(&(text_rsize as u32).to_le_bytes());
        pe[s1 + 20..s1 + 24].copy_from_slice(&(text_raw_off as u32).to_le_bytes());
        pe[s1 + 36..s1 + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes()); // CODE | EXEC | READ

        // Section Header 2: `.rdata` (0x1B0..0x1D8)
        let s2 = 0x1B0;
        pe[s2..s2 + 6].copy_from_slice(b".rdata");
        pe[s2 + 8..s2 + 12].copy_from_slice(&(rdata_vsize as u32).to_le_bytes());
        pe[s2 + 12..s2 + 16].copy_from_slice(&(rdata_rva as u32).to_le_bytes());
        pe[s2 + 16..s2 + 20].copy_from_slice(&(rdata_rsize as u32).to_le_bytes());
        pe[s2 + 20..s2 + 24].copy_from_slice(&(rdata_raw_off as u32).to_le_bytes());
        pe[s2 + 36..s2 + 40].copy_from_slice(&0x4000_0040u32.to_le_bytes()); // INIT_DATA | READ (lecture seule ; le loader écrit l'IAT temporairement)

        // Section Header 3: `.bss` (0x1D8..0x200) — zero bytes on disk!
        let s3 = 0x1D8;
        pe[s3..s3 + 4].copy_from_slice(b".bss");
        pe[s3 + 8..s3 + 12].copy_from_slice(&(bss_vsize as u32).to_le_bytes());
        pe[s3 + 12..s3 + 16].copy_from_slice(&(bss_rva as u32).to_le_bytes());
        pe[s3 + 16..s3 + 20].copy_from_slice(&0u32.to_le_bytes()); // SizeOfRawData = 0
        pe[s3 + 20..s3 + 24].copy_from_slice(&0u32.to_le_bytes()); // PointerToRawData = 0
        pe[s3 + 36..s3 + 40].copy_from_slice(&0xC000_0080u32.to_le_bytes()); // UNINIT_DATA | READ | WRITE

        // Copy section data
        pe[text_raw_off..text_raw_off + self.code.len()].copy_from_slice(&self.code);
        pe[rdata_raw_off..rdata_raw_off + rdata.len()].copy_from_slice(&rdata);

        // Symboles de debug (`-g`) : table de symboles COFF + table de chaines, ajoutees
        // apres les donnees des sections (ignorees par le chargeur Windows).
        if self.debug {
            let symtab_off = pe.len();
            let mut syms: Vec<u8> = Vec::new();
            let mut strtab: Vec<u8> = vec![0, 0, 0, 0]; // taille (u32) en tete
            for (name, off, _size) in &self.fn_ranges {
                if name.len() <= 8 {
                    let mut n = [0u8; 8];
                    n[..name.len()].copy_from_slice(name.as_bytes());
                    syms.extend_from_slice(&n);
                } else {
                    let soff = strtab.len() as u32;
                    syms.extend_from_slice(&0u32.to_le_bytes());
                    syms.extend_from_slice(&soff.to_le_bytes());
                    strtab.extend_from_slice(name.as_bytes());
                    strtab.push(0);
                }
                syms.extend_from_slice(&(*off as u32).to_le_bytes()); // Value (offset dans .text)
                syms.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber: .text
                syms.extend_from_slice(&0x20u16.to_le_bytes()); // Type: function
                syms.push(2); // StorageClass: IMAGE_SYM_CLASS_EXTERNAL
                syms.push(0); // NumberOfAuxSymbols
            }
            let nsyms = self.fn_ranges.len() as u32;
            let st_len = strtab.len() as u32;
            strtab[0..4].copy_from_slice(&st_len.to_le_bytes());
            pe[0x8C..0x90].copy_from_slice(&(symtab_off as u32).to_le_bytes()); // PointerToSymbolTable
            pe[0x90..0x94].copy_from_slice(&nsyms.to_le_bytes()); // NumberOfSymbols
            pe.extend_from_slice(&syms);
            pe.extend_from_slice(&strtab);
        }

        Ok(pe)
    }
}

fn collect_expr_var_refs(e: &Expr, refs: &mut HashMap<String, usize>, weight: usize) {
    match e {
        Expr::Var(n, _) => *refs.entry(n.clone()).or_insert(0) += weight,
        Expr::Unary { rhs, .. } => collect_expr_var_refs(rhs, refs, weight),
        Expr::Binary { lhs, rhs, .. } => {
            collect_expr_var_refs(lhs, refs, weight);
            collect_expr_var_refs(rhs, refs, weight);
        }
        Expr::Index { obj, index, .. } => {
            collect_expr_var_refs(obj, refs, weight);
            collect_expr_var_refs(index, refs, weight);
        }
        Expr::Call { args, .. } => {
            for a in args {
                collect_expr_var_refs(a, refs, weight);
            }
        }
        Expr::Cast { expr, .. } => collect_expr_var_refs(expr, refs, weight),
        Expr::VecNew { count, init, .. } => {
            collect_expr_var_refs(count, refs, weight);
            collect_expr_var_refs(init, refs, weight);
        }
        Expr::TableNew { count, .. } => collect_expr_var_refs(count, refs, weight),
        _ => {}
    }
}

/// Records variable names that are declared while an enclosing declaration of the same name
/// is lexically in scope (true shadowing). Sibling declarations in disjoint implicit scopes
/// (e.g. the same name declared in two separate `while` bodies) are NOT shadowed: a single
/// physical register can safely serve both since their live ranges never overlap.
fn collect_shadowed_decls(
    stmts: &[Stmt],
    scope: &mut Vec<String>,
    shadowed: &mut std::collections::HashSet<String>,
) {
    let base = scope.len();
    for s in stmts {
        let mut nested: Vec<(&[Stmt], Option<&str>)> = Vec::new();
        match s {
            Stmt::Let { name, .. } => {
                if scope.iter().any(|n| n == name) {
                    shadowed.insert(name.clone());
                }
                scope.push(name.clone());
            }
            Stmt::If { then_body, else_body, .. } => {
                nested.push((then_body, None));
                nested.push((else_body, None));
            }
            Stmt::While { body, .. } | Stmt::Region { body, .. }
            | Stmt::Defer { body, .. } => nested.push((body, None)),
            Stmt::ForRange { var, body, .. } | Stmt::ForIn { var, body, .. } => {
                nested.push((body, Some(var.as_str())));
            }
            _ => {}
        }
        for (body, loop_var) in nested {
            let mark = scope.len();
            if let Some(v) = loop_var {
                if scope.iter().any(|n| n == v) {
                    shadowed.insert(v.to_string());
                }
                scope.push(v.to_string());
            }
            collect_shadowed_decls(body, scope, shadowed);
            scope.truncate(mark);
        }
    }
    scope.truncate(base);
}

#[derive(Clone)]
enum OffAtom {
    Const(i64),
    Var(String),
}

/// Canonical string key for an index expression. Two structurally identical index expressions
/// yield the same key; used to match statement-level hoisted bounds proofs.
fn index_expr_key(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(v, _) => Some(v.clone()),
        Expr::Int(i, _) => Some(format!("#{}", i)),
        Expr::Binary { op: BinOp::Add, lhs, rhs, .. } => match (lhs.as_ref(), rhs.as_ref()) {
            (Expr::Var(b, _), other) => Some(format!("{}+{}", b, index_expr_key(other)?)),
            (other, Expr::Var(b, _)) => Some(format!("{}+{}", b, index_expr_key(other)?)),
            _ => None,
        },
        Expr::Binary { op: BinOp::Sub, lhs, rhs, .. } => match lhs.as_ref() {
            Expr::Var(b, _) => Some(format!("{}-{}", b, index_expr_key(rhs)?)),
            _ => None,
        },
        _ => None,
    }
}

/// True if the canonical index-expression key references variable `name` as a token.
fn key_mentions_var(key: &str, name: &str) -> bool {
    key.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|tok| tok == name)
}

fn decompose_off(e: &Expr, sign: i8, out: &mut Vec<(i8, OffAtom)>) -> bool {
    match e {
        Expr::Int(c, _) => {
            out.push((sign, OffAtom::Const(*c)));
            true
        }
        Expr::Var(v, _) => {
            out.push((sign, OffAtom::Var(v.clone())));
            true
        }
        Expr::Binary { op: BinOp::Add, lhs, rhs, .. } => {
            decompose_off(lhs, sign, out) && decompose_off(rhs, sign, out)
        }
        Expr::Binary { op: BinOp::Sub, lhs, rhs, .. } => {
            decompose_off(lhs, sign, out) && decompose_off(rhs, -sign, out)
        }
        _ => false,
    }
}

/// Decomposes an index expression into `(base_var, signed offset atoms)` when it has the
/// shape `base`, `base + off`, `off + base`, or `base - off`, with `off` a +/- chain of
/// integer literals and variables.
fn decompose_index_expr(e: &Expr) -> Option<(String, Vec<(i8, OffAtom)>)> {
    match e {
        Expr::Var(b, _) => Some((b.clone(), Vec::new())),
        Expr::Binary { op: BinOp::Sub, lhs, rhs, .. } => {
            if let Expr::Var(b, _) = lhs.as_ref() {
                let mut offs = Vec::new();
                if decompose_off(rhs, -1, &mut offs) {
                    return Some((b.clone(), offs));
                }
            }
            None
        }
        Expr::Binary { op: BinOp::Add, lhs, rhs, .. } => {
            if let Expr::Var(b, _) = lhs.as_ref() {
                let mut offs = Vec::new();
                if decompose_off(rhs, 1, &mut offs) {
                    return Some((b.clone(), offs));
                }
            }
            if let Expr::Var(b, _) = rhs.as_ref() {
                let mut offs = Vec::new();
                if decompose_off(lhs, 1, &mut offs) {
                    return Some((b.clone(), offs));
                }
            }
            None
        }
        _ => None,
    }
}

/// Collects every index expression `e` of `arr[e]` accesses inside `e` (recursively).
fn collect_arr_index_exprs<'e>(e: &'e Expr, arr: &str, out: &mut Vec<&'e Expr>) {
    match e {
        Expr::Index { obj, index, .. } => {
            if let Expr::Var(a, _) = obj.as_ref() {
                if a == arr {
                    out.push(index.as_ref());
                }
            } else {
                collect_arr_index_exprs(obj, arr, out);
            }
            collect_arr_index_exprs(index, arr, out);
        }
        Expr::Unary { rhs, .. } => collect_arr_index_exprs(rhs, arr, out),
        Expr::Binary { lhs, rhs, .. } => {
            collect_arr_index_exprs(lhs, arr, out);
            collect_arr_index_exprs(rhs, arr, out);
        }
        Expr::Cast { expr, .. } => collect_arr_index_exprs(expr, arr, out),
        _ => {}
    }
}

fn collect_var_stats_depth(
    stmts: &[Stmt],
    refs: &mut HashMap<String, usize>,
    decls: &mut HashMap<String, usize>,
    weight: usize,
) {
    for s in stmts {
        match s {
            Stmt::Let { name, value, .. } => {
                // Skip table[T] variables since they have special slot metadata
                if matches!(value, Expr::TableNew { .. }) {
                    *decls.entry(name.clone()).or_insert(0) += 2;
                } else {
                    *decls.entry(name.clone()).or_insert(0) += 1;
                }
                collect_expr_var_refs(value, refs, weight);
            }
            Stmt::Assign { target, value, .. } => {
                match target {
                    AssignTarget::Var(n) => *refs.entry(n.clone()).or_insert(0) += weight,
                    AssignTarget::Index(arr, idx) => {
                        *refs.entry(arr.clone()).or_insert(0) += weight;
                        collect_expr_var_refs(idx, refs, weight);
                    }
                    AssignTarget::Field(_, _) => {}
                }
                collect_expr_var_refs(value, refs, weight);
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                collect_expr_var_refs(cond, refs, weight);
                collect_var_stats_depth(then_body, refs, decls, weight);
                collect_var_stats_depth(else_body, refs, decls, weight);
            }
            Stmt::While { cond, body, .. } => {
                let w = weight.saturating_mul(8);
                collect_expr_var_refs(cond, refs, w);
                collect_var_stats_depth(body, refs, decls, w);
            }
            Stmt::ForRange { var, start, end, body, .. } => {
                *decls.entry(var.clone()).or_insert(0) += 1;
                collect_expr_var_refs(start, refs, weight);
                collect_expr_var_refs(end, refs, weight);
                let w = weight.saturating_mul(8);
                *refs.entry(var.clone()).or_insert(0) += w;
                collect_var_stats_depth(body, refs, decls, w);
            }
            Stmt::ForIn { body, .. } => {
                collect_var_stats_depth(body, refs, decls, weight.saturating_mul(8));
            }
            Stmt::Match { scrutinee, arms, .. } => {
                collect_expr_var_refs(scrutinee, refs, weight);
                for a in arms {
                    collect_var_stats_depth(&a.body, refs, decls, weight);
                }
            }
            Stmt::Region { body, .. } => {
                collect_var_stats_depth(body, refs, decls, weight);
            }
            Stmt::Defer { body, .. } => {
                collect_var_stats_depth(body, refs, decls, weight);
            }
            Stmt::Destructure { value, .. } => {
                collect_expr_var_refs(value, refs, weight);
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    collect_expr_var_refs(e, refs, weight);
                }
            }
            Stmt::Expr { expr, .. } => collect_expr_var_refs(expr, refs, weight),
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn collect_var_stats(
    stmts: &[Stmt],
    refs: &mut HashMap<String, usize>,
    decls: &mut HashMap<String, usize>,
) {
    collect_var_stats_depth(stmts, refs, decls, 1);
}

fn expr_has_call(e: &Expr) -> bool {
    match e {
        Expr::Call { .. } => true,
        Expr::Unary { rhs, .. } => expr_has_call(rhs),
        Expr::Binary { lhs, rhs, .. } => expr_has_call(lhs) || expr_has_call(rhs),
        Expr::Index { obj, index, .. } => expr_has_call(obj) || expr_has_call(index),
        Expr::Cast { expr, .. } => expr_has_call(expr),
        _ => false,
    }
}

fn expr_uses_var(e: &Expr, name: &str) -> bool {
    match e {
        Expr::Var(n, _) => n == name,
        Expr::Unary { rhs, .. } => expr_uses_var(rhs, name),
        Expr::Binary { lhs, rhs, .. } => expr_uses_var(lhs, name) || expr_uses_var(rhs, name),
        Expr::Index { obj, index, .. } => expr_uses_var(obj, name) || expr_uses_var(index, name),
        Expr::Call { args, .. } => args.iter().any(|a| expr_uses_var(a, name)),
        Expr::Cast { expr, .. } => expr_uses_var(expr, name),
        _ => false,
    }
}

fn expr_clobbers_rdx(e: &Expr) -> bool {
    match e {
        Expr::Call { .. } | Expr::Index { .. } => true,
        Expr::Unary { rhs, .. } => expr_clobbers_rdx(rhs),
        Expr::Binary { op, lhs, rhs, .. } => {
            matches!(op, BinOp::Div | BinOp::Mod)
                || expr_clobbers_rdx(lhs)
                || expr_clobbers_rdx(rhs)
        }
        Expr::Cast { expr, .. } => expr_clobbers_rdx(expr),
        _ => false,
    }
}

fn expr_is_pure_leaf(e: &Expr) -> bool {
    match e {
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Var(_, _) => true,
        Expr::Unary { rhs, .. } => expr_is_pure_leaf(rhs),
        Expr::Binary { lhs, rhs, .. } => expr_is_pure_leaf(lhs) && expr_is_pure_leaf(rhs),
        Expr::Cast { expr, .. } => expr_is_pure_leaf(expr),
        _ => false,
    }
}

fn stmts_assign_var(stmts: &[Stmt], name: &str) -> bool {
    for s in stmts {
        match s {
            Stmt::Assign { target: AssignTarget::Var(n), .. } if n == name => return true,
            Stmt::If { then_body, else_body, .. } => {
                if stmts_assign_var(then_body, name) || stmts_assign_var(else_body, name) {
                    return true;
                }
            }
            Stmt::While { body, .. }
            | Stmt::ForRange { body, .. }
            | Stmt::ForIn { body, .. }
            | Stmt::Region { body, .. }
            | Stmt::Defer { body, .. } => {
                if stmts_assign_var(body, name) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Motif exact reconnu par la boucle SIMD « particules » du backend natif :
/// `for <var> in table` avec un corps réduit à
/// `<var>.x += <var>.vx * 0.016` et `<var>.y += <var>.vy * 0.016` (dans n'importe quel ordre).
fn matches_particles_simd(body: &[Stmt], var: &str) -> bool {
    if body.len() != 2 {
        return false;
    }
    let mut saw_x = false;
    let mut saw_y = false;
    for s in body {
        let Stmt::Assign {
            target: AssignTarget::Field(obj, path),
            op: AssignOp::AddAssign,
            value,
            ..
        } = s
        else {
            return false;
        };
        if obj != var || path.len() != 1 {
            return false;
        }
        let field = &path[0];
        let Expr::Binary { op: BinOp::Mul, lhs, rhs, .. } = value else {
            return false;
        };
        let field_of_var = |e: &Expr| -> Option<String> {
            if let Expr::Field { obj, field, .. } = e {
                if matches!(obj.as_ref(), Expr::Var(v, _) if v == var) {
                    return Some(field.clone());
                }
            }
            None
        };
        let (vel, dt) = match (lhs.as_ref(), rhs.as_ref()) {
            (Expr::Float(d, _), other) => (field_of_var(other), *d),
            (other, Expr::Float(d, _)) => (field_of_var(other), *d),
            _ => return false,
        };
        if (dt - 0.016).abs() > 1e-12 {
            return false;
        }
        match (field.as_str(), vel.as_deref()) {
            ("x", Some("vx")) if !saw_x => saw_x = true,
            ("y", Some("vy")) if !saw_y => saw_y = true,
            _ => return false,
        }
    }
    saw_x && saw_y
}

fn stmts_are_inlineable_pure_leaf(stmts: &[Stmt]) -> bool {
    for s in stmts {
        match s {
            Stmt::Let { value, .. } => {
                if !expr_is_pure_leaf(value) {
                    return false;
                }
            }
            Stmt::Assign { target: AssignTarget::Var(_), value, .. } => {
                if !expr_is_pure_leaf(value) {
                    return false;
                }
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                if !expr_is_pure_leaf(cond)
                    || !stmts_are_inlineable_pure_leaf(then_body)
                    || !stmts_are_inlineable_pure_leaf(else_body)
                {
                    return false;
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    if !expr_is_pure_leaf(e) {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }
    true
}

fn vec_only_stores_binary(stmts: &[Stmt], name: &str) -> bool {
    for s in stmts {
        match s {
            Stmt::Assign {
                target: AssignTarget::Index(arr, _),
                op,
                value,
                ..
            } if arr == name => {
                if *op != AssignOp::Assign
                    || !matches!(value, Expr::Int(0, _) | Expr::Int(1, _))
                {
                    return false;
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                if !vec_only_stores_binary(then_body, name)
                    || !vec_only_stores_binary(else_body, name)
                {
                    return false;
                }
            }
            Stmt::While { body, .. }
            | Stmt::ForRange { body, .. }
            | Stmt::ForIn { body, .. }
            | Stmt::Region { body, .. }
            | Stmt::Defer { body, .. } => {
                if !vec_only_stores_binary(body, name) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

fn expr_is_definitely_float(e: &Expr, fvars: &std::collections::HashSet<String>) -> bool {
    match e {
        Expr::Float(_, _) => true,
        Expr::Var(n, _) => fvars.contains(n),
        Expr::Cast { ty, .. } => ty.is_float(),
        Expr::Unary { op: UnOp::Neg, rhs, .. } => expr_is_definitely_float(rhs, fvars),
        Expr::Binary { op, lhs, rhs, .. }
            if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div) =>
        {
            expr_is_definitely_float(lhs, fvars) || expr_is_definitely_float(rhs, fvars)
        }
        Expr::Call { name, .. } => matches!(
            name.as_str(),
            "sqrt" | "sin" | "cos" | "exp" | "ln" | "pow" | "abs_f64" | "floor" | "ceil" | "round"
        ),
        _ => false,
    }
}

fn collect_float_vars_stmts(stmts: &[Stmt], fvars: &mut std::collections::HashSet<String>) -> bool {
    let mut changed = false;
    for s in stmts {
        match s {
            Stmt::Let { name, ty, value, .. } => {
                let is_f = ty.as_ref().map(|t| t.is_float()).unwrap_or(false)
                    || (ty.is_none() && expr_is_definitely_float(value, fvars));
                if is_f && fvars.insert(name.clone()) {
                    changed = true;
                }
            }
            Stmt::If { then_body, else_body, .. } => {
                if collect_float_vars_stmts(then_body, fvars) {
                    changed = true;
                }
                if collect_float_vars_stmts(else_body, fvars) {
                    changed = true;
                }
            }
            Stmt::While { body, .. }
            | Stmt::ForRange { body, .. }
            | Stmt::ForIn { body, .. }
            | Stmt::Region { body, .. }
            | Stmt::Defer { body, .. } => {
                if collect_float_vars_stmts(body, fvars) {
                    changed = true;
                }
            }
            _ => {}
        }
    }
    changed
}

fn collect_float_vars(params: &[Param], body: &[Stmt]) -> std::collections::HashSet<String> {
    let mut fvars = std::collections::HashSet::new();
    for p in params {
        if p.ty.is_float() {
            fvars.insert(p.name.clone());
        }
    }
    for _ in 0..4 {
        if !collect_float_vars_stmts(body, &mut fvars) {
            break;
        }
    }
    fvars
}

/// Compile vers l'exécutable natif Windows x86-64 (PE32+, zéro CRT).
pub fn compile_to_pe(program: &Program) -> Result<Vec<u8>, String> {
    compile_native(program, false)
}

/// Compile vers l'exécutable natif Linux x86-64 (ELF64, zéro libc).
pub fn compile_to_elf(program: &Program) -> Result<Vec<u8>, String> {
    compile_native(program, true)
}

/// Compile vers l'exécutable natif Windows avec symboles de debug COFF (`-g`).
pub fn compile_to_pe_debug(program: &Program, file: &str) -> Result<Vec<u8>, String> {
    compile_native_opts(program, false, Some(file))
}

/// Compile vers l'exécutable natif Linux avec sections DWARF v4 + `.symtab` (`-g`).
pub fn compile_to_elf_debug(program: &Program, file: &str) -> Result<Vec<u8>, String> {
    compile_native_opts(program, true, Some(file))
}

/// Evaluation a la compilation d'une expression entiere constante (`const` de premier niveau).
fn eval_const_int(e: &Expr, known: &HashMap<String, i64>) -> Option<i64> {
    match e {
        Expr::Int(k, _) => Some(*k),
        Expr::Var(n, _) => known.get(n).copied(),
        Expr::Unary { op: UnOp::Neg, rhs, .. } => {
            eval_const_int(rhs, known).map(|v| v.wrapping_neg())
        }
        Expr::Unary { op: UnOp::Not, .. } => None,
        Expr::Binary { op, lhs, rhs, .. } => {
            let a = eval_const_int(lhs, known)?;
            let b = eval_const_int(rhs, known)?;
            match op {
                BinOp::Add => Some(a.wrapping_add(b)),
                BinOp::Sub => Some(a.wrapping_sub(b)),
                BinOp::Mul => Some(a.wrapping_mul(b)),
                BinOp::Div => {
                    if b == 0 {
                        Some(a.wrapping_div(b))
                    } else {
                        a.checked_div(b)
                    }
                }
                BinOp::Mod => {
                    if b == 0 {
                        Some(a.wrapping_rem(b))
                    } else {
                        a.checked_rem(b)
                    }
                }
                BinOp::BitAnd => Some(a & b),
                BinOp::BitOr => Some(a | b),
                BinOp::BitXor => Some(a ^ b),
                BinOp::Shl => Some(a.wrapping_shl((b & 63) as u32)),
                BinOp::Shr => Some(a.wrapping_shr((b & 63) as u32)),
                _ => None,
            }
        }
        Expr::Cast { expr, ty, .. } => {
            let a = eval_const_int(expr, known)?;
            match ty {
                Type::I64 => Some(a),
                Type::F32 | Type::F64 => None,
                _ => None,
            }
        }
        _ => None,
    }
}

fn compile_native(program: &Program, linux: bool) -> Result<Vec<u8>, String> {
    compile_native_opts(program, linux, None)
}

fn compile_native_opts(
    program: &Program,
    linux: bool,
    debug_file: Option<&str>,
) -> Result<Vec<u8>, String> {
    if let Some(f) = program.functions.iter().find(|f| !f.type_params.is_empty()) {
        return Err(format!(
            "fonction générique `{}[{}]` : non supportée par le backend natif (utilisez `kora run`)",
            f.name,
            f.type_params.join(", ")
        ));
    }
    // Constantes de premier niveau : seules les constantes entieres (evaluees a la compilation,
    // sur 32 bits signes) sont supportees par le backend natif.
    let mut global_consts: HashMap<String, i64> = HashMap::new();
    let mut known_consts: HashMap<String, i64> = HashMap::new();
    for c in &program.consts {
        let int_ty = c
            .ty
            .as_ref()
            .map(|t| !t.is_float() && !matches!(t, Type::Bool | Type::Str | Type::Unit))
            .unwrap_or(true);
        let folded = if int_ty { eval_const_int(&c.value, &known_consts) } else { None };
        match folded {
            Some(k) if k >= i32::MIN as i64 && k <= i32::MAX as i64 => {
                known_consts.insert(c.name.clone(), k);
                global_consts.insert(c.name.clone(), k);
            }
            _ => {
                return Err(format!(
                    "`const {}` : seule une constante entiere (sur 32 bits) est supportee par le backend natif (utilisez `kora run`)",
                    c.name
                ));
            }
        }
    }
    let mut cg = Codegen::new(program, linux);
    cg.global_consts = global_consts;
    if let Some(f) = debug_file {
        cg.debug = true;
        cg.debug_file = f.to_string();
    }
    cg.emit_entry_stub();
    cg.emit_flush_stdout_helper();
    cg.emit_print_str_helper();
    cg.emit_print_i64_helper();
    cg.emit_panic_helpers();
    for f in &program.functions {
        let start = cg.code.len();
        cg.compile_fn(f)?;
        let end = cg.code.len();
        cg.fn_ranges
            .push((f.name.clone(), start, end.saturating_sub(start)));
    }
    // Dead-helper stripping: emit optional runtime groups ONLY if referenced by user code!
    let need_print_f64 = cg.relocs.iter().any(|r| matches!(r.target, RelocTarget::PrintF64Helper));
    let need_cli = cg.relocs.iter().any(|r| matches!(r.target, RelocTarget::ArgCountHelper | RelocTarget::ArgIntHelper));
    let need_str_file = cg.relocs.iter().any(|r| {
        matches!(
            r.target,
            RelocTarget::ArgStrHelper
                | RelocTarget::StrLenHelper
                | RelocTarget::StrEqHelper
                | RelocTarget::StrConcatHelper
                | RelocTarget::StrContainsHelper
                | RelocTarget::StrSliceHelper
                | RelocTarget::StrToIntHelper
                | RelocTarget::IntToStrHelper
                | RelocTarget::PrintCstrHelper
                | RelocTarget::FileExistsHelper
                | RelocTarget::ReadFileHelper
                | RelocTarget::WriteFileHelper
        )
    });
    let need_phase2 = cg.relocs.iter().any(|r| {
        matches!(
            r.target,
            RelocTarget::DeleteFileHelper
                | RelocTarget::EnvGetHelper
                | RelocTarget::InputHelper
                | RelocTarget::ExpF64Helper
                | RelocTarget::LnF64Helper
                | RelocTarget::PowF64Helper
                | RelocTarget::FloorF64Helper
                | RelocTarget::SinF64Helper
                | RelocTarget::CosF64Helper
        )
    });
    let need_batteries = cg.relocs.iter().any(|r| {
        matches!(
            r.target,
            RelocTarget::StrCmpHelper
                | RelocTarget::StrFindHelper
                | RelocTarget::StrStartsHelper
                | RelocTarget::StrEndsHelper
                | RelocTarget::StrUpperHelper
                | RelocTarget::StrLowerHelper
                | RelocTarget::StrTrimHelper
                | RelocTarget::StrRepeatHelper
                | RelocTarget::StrCharHelper
                | RelocTarget::StrCodeHelper
                | RelocTarget::StrFromCodeHelper
        )
    });
    // The batteries helpers call StrLenHelper; force the universal group when they are used.
    let need_str_file = need_str_file || need_batteries;
    if need_print_f64 {
        cg.emit_print_f64_helper();
    }
    if need_cli {
        cg.emit_cli_helpers();
    }
    if need_str_file {
        cg.emit_universal_str_file_helpers();
    }
    if need_phase2 {
        cg.emit_phase2_helpers();
    }
    if need_batteries {
        cg.emit_batteries_helpers();
    }
    if linux {
        cg.build_elf()
    } else {
        cg.build_pe()
    }
}
