//! Backend ELF x86-64 (Linux) : en-tête ELF64 + segment PT_LOAD unique, et
//! shims Linux pour les 16 imports kernel32 utilisés par le code généré.
//!
//! Le code généré par `x64_pe.rs` suit l'ABI Win64 en interne (args rcx/rdx/r8/r9,
//! entrée de fonction avec rsp % 16 == 8, rsi/rdi/rbx/rbp/r12-r15 callee-saved).
//! Chaque appel `call [rip+slot]` (FF 15) passe par l'IAT : en PE elle pointe sur
//! les imports kernel32, en ELF elle pointe sur les shims ci-dessous, qui
//! traduisent chaque appel en appels système Linux (syscall direct, zéro libc).
//!
//! Contraintes des shims :
//! - préserver rsi et rdi (callee-saved en Win64, épinglés par le codegen) ;
//! - ne jamais toucher rbx, rbp, r12-r15 ni les XMM ;
//! - l'IAT ELF est une table d'adresses absolues 64 bits en .rdata (ET_EXEC fixe).

use crate::x64_pe::BSS_TOTAL_SIZE;

/// Emplacements réservés en fin de .bss pour le démarrage Linux.
/// (0..BSS_TOTAL_SIZE est utilisé par le runtime : handle/longueur/buffer stdout)
pub const LINUX_ARGC_OFF: usize = BSS_TOTAL_SIZE;
pub const LINUX_ARGV_OFF: usize = BSS_TOTAL_SIZE + 8;
pub const LINUX_ENVP_OFF: usize = BSS_TOTAL_SIZE + 16;
pub const LINUX_CMDLINE_OFF: usize = BSS_TOTAL_SIZE + 24;
pub const LINUX_CMDLINE_SIZE: usize = 65536;
pub const LINUX_BSS_SIZE: usize = LINUX_CMDLINE_OFF + LINUX_CMDLINE_SIZE;

/// Adresse de base de l'image ELF (ET_EXEC) et adresse virtuelle du code.
pub const ELF_IMAGE_BASE: u64 = 0x40_0000;
const ELF_TEXT_OFF: usize = 0x1000;
pub const ELF_TEXT_VADDR: u64 = ELF_IMAGE_BASE + ELF_TEXT_OFF as u64;

pub struct LinuxShims {
    /// Offset (dans le code complet) du shim de chaque slot kernel32 0..16.
    pub slot_offsets: Vec<usize>,
    /// Offset d'un petit stub `xor eax, eax; ret` pour les slots non implémentés (GUI).
    pub fallback_offset: usize,
    /// Relocations RIP-relatives internes aux shims vers le .bss :
    /// (patch_offset dans le code, bss_off).
    pub bss_fixups: Vec<(usize, usize)>,
}

/// Mini-assembleur local aux shims : labels, sauts relatifs et fixups .bss.
struct Asm<'a> {
    out: &'a mut Vec<u8>,
    labels: Vec<(&'static str, usize)>,
    fixups: Vec<(usize, &'static str)>,
}

impl<'a> Asm<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Asm {
            out,
            labels: Vec::new(),
            fixups: Vec::new(),
        }
    }

    fn raw(&mut self, bs: &[u8]) {
        self.out.extend_from_slice(bs);
    }

    fn label(&mut self, name: &'static str) {
        let here = self.out.len();
        self.labels.push((name, here));
    }

    /// jcc rel32 (0F 8x)
    fn jcc(&mut self, cc: u8, label: &'static str) {
        self.out.push(0x0F);
        self.out.push(cc);
        let pos = self.out.len();
        self.out.extend_from_slice(&[0u8; 4]);
        self.fixups.push((pos, label));
    }

    /// jmp rel32 (E9)
    fn jmp(&mut self, label: &'static str) {
        self.out.push(0xE9);
        let pos = self.out.len();
        self.out.extend_from_slice(&[0u8; 4]);
        self.fixups.push((pos, label));
    }

    /// Émet `prefix` puis un disp32 RIP-relatif vers un emplacement du .bss.
    fn bss_rel(&mut self, prefix: &[u8], bss_off: usize, fixups: &mut Vec<(usize, usize)>) {
        self.out.extend_from_slice(prefix);
        fixups.push((self.out.len(), bss_off));
        self.out.extend_from_slice(&[0u8; 4]);
    }

    fn finish(&mut self) {
        for (pos, name) in self.fixups.drain(..) {
            let target = self
                .labels
                .iter()
                .rev()
                .find(|(n, _)| *n == name)
                .map(|(_, p)| *p)
                .expect("label de shim manquant");
            let disp = (target as i64 - (pos + 4) as i64) as i32;
            self.out[pos..pos + 4].copy_from_slice(&disp.to_le_bytes());
        }
    }
}

/// Numéros d'appel système Linux x86-64 utilisés par les shims.
const SYS_READ: u32 = 0;
const SYS_WRITE: u32 = 1;
const SYS_CLOSE: u32 = 3;
const SYS_FSTAT: u32 = 5;
const SYS_MMAP: u32 = 9;
const SYS_MUNMAP: u32 = 11;
const SYS_NANOSLEEP: u32 = 35;
const SYS_UNLINK: u32 = 87;
const SYS_CLOCK_GETTIME: u32 = 228;
const SYS_EXIT_GROUP: u32 = 231;
const SYS_OPENAT: u32 = 257;
const SYS_NEWFSTATAT: u32 = 262;

/// Émet la séquence syscall `mov eax, nr` (B8 imm32) `; syscall` (0F 05).
fn syscall_nr(a: &mut Asm, nr: u32) {
    a.raw(&[0xB8]);
    a.raw(&nr.to_le_bytes());
    a.raw(&[0x0F, 0x05]);
}

/// Émet les 16 shims kernel32 + le stub de repli, à la suite de `code`.
pub fn append_shims(code: &mut Vec<u8>) -> LinuxShims {
    let mut slot_offsets = Vec::with_capacity(16);
    let mut bss_fixups: Vec<(usize, usize)> = Vec::new();

    // ---- slot 0 : ExitProcess(rcx) -> exit_group(edi=ecx)
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x89, 0xCF]); // mov edi, ecx
        syscall_nr(&mut a, SYS_EXIT_GROUP);
        a.raw(&[0x0F, 0x0B]); // ud2 (ne revient jamais)
        a.finish();
    }

    // ---- slot 1 : GetStdHandle(rcx) : STD_INPUT(-10) -> fd 0, sinon fd 1
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
        a.raw(&[0x83, 0xF9, 0xF6]); // cmp ecx, -10
        a.jcc(0x85, "out"); // jne out
        a.raw(&[0x31, 0xC0]); // xor eax, eax
        a.label("out");
        a.raw(&[0xC3]);
        a.finish();
    }

    // ---- slot 2 : WriteFile(rcx=fd, rdx=buf, r8=len, r9=&written)
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x89, 0xCF]); // mov rdi, rcx
        a.raw(&[0x48, 0x89, 0xD6]); // mov rsi, rdx
        a.raw(&[0x4C, 0x89, 0xC2]); // mov rdx, r8
        syscall_nr(&mut a, SYS_WRITE);
        a.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        a.jcc(0x88, "fail"); // js fail
        a.raw(&[0x4D, 0x85, 0xC9]); // test r9, r9
        a.jcc(0x84, "nowr"); // jz nowr
        a.raw(&[0x49, 0x89, 0x01]); // mov [r9], rax
        a.label("nowr");
        a.raw(&[0x5F, 0x5E]); // pop rdi; pop rsi
        a.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]); // mov eax, 1; ret
        a.label("fail");
        a.raw(&[0x5F, 0x5E]); // pop rdi; pop rsi
        a.raw(&[0x31, 0xC0, 0xC3]); // xor eax, eax; ret
        a.finish();
    }

    // ---- slot 3 : VirtualAlloc(rcx, rdx=size, r8, r9) -> mmap anonyme
    // La taille totale mmapée est stockée en [base] et le pointeur retourné vaut
    // base + 16 (aligné 16 pour les XMM), pour que VirtualFree puisse munmap.
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x85, 0xD2]); // test rdx, rdx
        a.jcc(0x8E, "fail"); // jle fail (taille <= 0 : VirtualAlloc echoue)
        a.raw(&[0x49, 0x89, 0xD2]); // mov r10, rdx (size)
        a.raw(&[0x49, 0x83, 0xC2, 0x10]); // add r10, 16
        a.raw(&[0x31, 0xFF]); // xor edi, edi (addr = NULL)
        a.raw(&[0x4C, 0x89, 0xD6]); // mov rsi, r10 (len)
        a.raw(&[0xBA, 0x03, 0x00, 0x00, 0x00]); // mov edx, 3 (PROT_READ|WRITE)
        a.raw(&[0x41, 0xBA, 0x22, 0x00, 0x00, 0x00]); // mov r10d, 0x22 (MAP_PRIVATE|ANONYMOUS)
        a.raw(&[0x49, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov r8, -1
        a.raw(&[0x45, 0x31, 0xC9]); // xor r9d, r9d
        syscall_nr(&mut a, SYS_MMAP);
        a.raw(&[0x48, 0x3D, 0x00, 0xF0, 0xFF, 0xFF]); // cmp rax, -4096
        a.jcc(0x83, "fail"); // jae fail
        a.raw(&[0x48, 0x89, 0x30]); // mov [rax], rsi (taille totale mmapée en tête de page)
        a.raw(&[0x48, 0x83, 0xC0, 0x10]); // add rax, 16
        a.raw(&[0x5F, 0x5E, 0xC3]); // pop rdi; pop rsi; ret
        a.label("fail");
        a.raw(&[0x5F, 0x5E, 0x31, 0xC0, 0xC3]); // pop rdi; pop rsi; xor eax, eax; ret
        a.finish();
    }

    // ---- slot 4 : VirtualFree(rcx=ptr, rdx, r8)
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        a.jcc(0x84, "fail"); // jz fail
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x89, 0xCF]); // mov rdi, rcx
        a.raw(&[0x48, 0x81, 0xE7, 0x00, 0xF0, 0xFF, 0xFF]); // and rdi, -4096
        a.raw(&[0x48, 0x8B, 0x37]); // mov rsi, [rdi] (taille totale)
        syscall_nr(&mut a, SYS_MUNMAP);
        a.raw(&[0x5F, 0x5E]); // pop rdi; pop rsi
        a.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]); // mov eax, 1; ret
        a.label("fail");
        a.raw(&[0x31, 0xC0, 0xC3]); // xor eax, eax; ret
        a.finish();
    }

    // ---- slot 5 : GetTickCount64() -> millisecondes CLOCK_MONOTONIC
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x83, 0xEC, 0x20]); // sub rsp, 32
        a.raw(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1 (CLOCK_MONOTONIC)
        a.raw(&[0x48, 0x89, 0xE6]); // mov rsi, rsp
        syscall_nr(&mut a, SYS_CLOCK_GETTIME);
        a.raw(&[0x48, 0x8B, 0x3C, 0x24]); // mov rdi, [rsp] (tv_sec)
        a.raw(&[0x48, 0x6B, 0xFF, 0x64]); // imul rdi, rdi, 100
        a.raw(&[0x48, 0x8B, 0x74, 0x24, 0x08]); // mov rsi, [rsp+8] (tv_nsec)
        a.raw(&[0x48, 0x69, 0xF6, 0xE8, 0x03, 0x00, 0x00]); // imul rsi, rsi, 1000
        // rsi / 1_000_000 par multiplication magique (0x434D63D782DE1B43 >> 90)
        a.raw(&[0x48, 0xB8, 0x43, 0x1B, 0xDE, 0x82, 0xD7, 0x63, 0x4D, 0x43]);
        a.raw(&[0x48, 0xF7, 0xE6]); // mul rsi
        a.raw(&[0x48, 0xC1, 0xEA, 0x1A]); // shr rdx, 26
        a.raw(&[0x48, 0x89, 0xD0]); // mov rax, rdx
        a.raw(&[0x48, 0x01, 0xF8]); // add rax, rdi
        a.raw(&[0x48, 0x83, 0xC4, 0x20]); // add rsp, 32
        a.raw(&[0x5F, 0x5E, 0xC3]); // pop rdi; pop rsi; ret
        a.finish();
    }

    // ---- slot 6 : Sleep(rcx = ms) -> nanosleep
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x83, 0xEC, 0x20]); // sub rsp, 32
        a.raw(&[0x48, 0x89, 0xC8]); // mov rax, rcx
        a.raw(&[0x31, 0xD2]); // xor edx, edx
        a.raw(&[0xB9, 0xE8, 0x03, 0x00, 0x00]); // mov ecx, 1000
        a.raw(&[0x48, 0xF7, 0xF1]); // div rcx
        a.raw(&[0x48, 0x89, 0x04, 0x24]); // mov [rsp], rax (tv_sec)
        a.raw(&[0x48, 0x69, 0xD2, 0x40, 0x42, 0x0F, 0x00]); // imul rdx, rdx, 1000000
        a.raw(&[0x48, 0x89, 0x54, 0x24, 0x08]); // mov [rsp+8], rdx (tv_nsec)
        a.raw(&[0x48, 0x89, 0xE7]); // mov rdi, rsp
        a.raw(&[0x31, 0xF6]); // xor esi, esi
        syscall_nr(&mut a, SYS_NANOSLEEP);
        a.raw(&[0x48, 0x83, 0xC4, 0x20]); // add rsp, 32
        a.raw(&[0x5F, 0x5E, 0xC3]); // pop rdi; pop rsi; ret
        a.finish();
    }

    // ---- slot 7 : GetCommandLineA() -> argv[0..argc] joints par des espaces
    // dans le buffer CMDLINE du .bss (les helpers arg_count/arg_int/arg_str
    // analysent cette chaîne tels quels).
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.bss_rel(&[0x4C, 0x8D, 0x15], LINUX_CMDLINE_OFF, &mut bss_fixups); // lea r10, [rip+cmdline]
        a.bss_rel(&[0x48, 0x8B, 0x0D], LINUX_ARGC_OFF, &mut bss_fixups); // mov rcx, [rip+argc]
        a.bss_rel(&[0x48, 0x8B, 0x15], LINUX_ARGV_OFF, &mut bss_fixups); // mov rdx, [rip+argv]
        a.raw(&[0x31, 0xFF]); // xor edi, edi (i)
        a.raw(&[0x45, 0x31, 0xC0]); // xor r8d, r8d (aucun argument emis ?)
        a.label("outer");
        a.raw(&[0x48, 0x39, 0xCF]); // cmp rdi, rcx
        a.jcc(0x83, "done"); // jae done
        a.raw(&[0x4D, 0x85, 0xC0]); // test r8, r8
        a.jcc(0x84, "nospace"); // jz nospace
        a.raw(&[0x41, 0xC6, 0x02, 0x20]); // mov byte [r10], ' '
        a.raw(&[0x49, 0xFF, 0xC2]); // inc r10
        a.label("nospace");
        a.raw(&[0x49, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00]); // mov r8, 1
        a.raw(&[0x4C, 0x8B, 0x0C, 0xFA]); // mov r9, [rdx + rdi*8] (src = argv[i])
        // Un argument contenant espace/tabulation est mis entre guillemets pour que
        // le parseur de ligne de commande des helpers arg_* le retrouve tel quel.
        a.raw(&[0x4D, 0x89, 0xCB]); // mov r11, r9
        a.raw(&[0x31, 0xF6]); // xor esi, esi (besoin de guillemets ?)
        a.label("scan");
        a.raw(&[0x41, 0x0F, 0xB6, 0x03]); // movzx eax, byte [r11]
        a.raw(&[0x85, 0xC0]); // test eax, eax
        a.jcc(0x84, "scandone"); // jz scandone
        a.raw(&[0x3C, 0x20]); // cmp al, ' '
        a.jcc(0x84, "foundws"); // je foundws
        a.raw(&[0x3C, 0x09]); // cmp al, '\t'
        a.jcc(0x85, "scannext"); // jne scannext
        a.label("foundws");
        a.raw(&[0xBE, 0x01, 0x00, 0x00, 0x00]); // mov esi, 1
        a.jmp("scandone");
        a.label("scannext");
        a.raw(&[0x49, 0xFF, 0xC3]); // inc r11
        a.jmp("scan");
        a.label("scandone");
        a.raw(&[0x85, 0xF6]); // test esi, esi
        a.jcc(0x84, "noquote1"); // jz noquote1
        a.raw(&[0x41, 0xC6, 0x02, b'"']); // mov byte [r10], '"'
        a.raw(&[0x49, 0xFF, 0xC2]); // inc r10
        a.label("noquote1");
        a.label("copy");
        a.raw(&[0x41, 0x0F, 0xB6, 0x01]); // movzx eax, byte [r9]
        a.raw(&[0x85, 0xC0]); // test eax, eax
        a.jcc(0x84, "copydone"); // jz copydone
        a.raw(&[0x41, 0x88, 0x02]); // mov [r10], al
        a.raw(&[0x49, 0xFF, 0xC1]); // inc r9
        a.raw(&[0x49, 0xFF, 0xC2]); // inc r10
        a.jmp("copy");
        a.label("copydone");
        a.raw(&[0x85, 0xF6]); // test esi, esi
        a.jcc(0x84, "noquote2"); // jz noquote2
        a.raw(&[0x41, 0xC6, 0x02, b'"']); // mov byte [r10], '"'
        a.raw(&[0x49, 0xFF, 0xC2]); // inc r10
        a.label("noquote2");
        a.raw(&[0x48, 0xFF, 0xC7]); // inc rdi
        a.jmp("outer");
        a.label("done");
        a.raw(&[0x41, 0xC6, 0x02, 0x00]); // mov byte [r10], 0
        a.bss_rel(&[0x48, 0x8D, 0x05], LINUX_CMDLINE_OFF, &mut bss_fixups); // lea rax, [rip+cmdline]
        a.raw(&[0x5F, 0x5E, 0xC3]); // pop rdi; pop rsi; ret
        a.finish();
    }

    // ---- slot 8 : CreateFileA(rcx=path, rdx=access) -> openat
    // GENERIC_WRITE (0x40000000) -> O_WRONLY|O_CREAT|O_TRUNC (0x241), sinon O_RDONLY.
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x89, 0xCE]); // mov rsi, rcx (path)
        a.raw(&[0x41, 0xBA, 0x41, 0x02, 0x00, 0x00]); // mov r10d, 0x241
        a.raw(&[0x31, 0xC0]); // xor eax, eax
        a.raw(&[0xF7, 0xC2, 0x00, 0x00, 0x00, 0x40]); // test edx, 0x40000000
        a.raw(&[0x4C, 0x0F, 0x44, 0xD0]); // cmovz r10, rax (0 = O_RDONLY si pas de bit GENERIC_WRITE)
        a.raw(&[0x48, 0xC7, 0xC7, 0x9C, 0xFF, 0xFF, 0xFF]); // mov rdi, -100 (AT_FDCWD)
        a.raw(&[0x44, 0x89, 0xD2]); // mov edx, r10d (flags)
        a.raw(&[0x41, 0xBA, 0xA4, 0x01, 0x00, 0x00]); // mov r10d, 0644 (mode)
        syscall_nr(&mut a, SYS_OPENAT);
        a.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        a.jcc(0x89, "ok"); // jns ok
        a.raw(&[0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov rax, -1
        a.label("ok");
        a.raw(&[0x5F, 0x5E, 0xC3]); // pop rdi; pop rsi; ret
        a.finish();
    }

    // ---- slot 9 : ReadFile(rcx=fd, rdx=buf, r8=len, r9=&read)
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x89, 0xCF]); // mov rdi, rcx
        a.raw(&[0x48, 0x89, 0xD6]); // mov rsi, rdx
        a.raw(&[0x4C, 0x89, 0xC2]); // mov rdx, r8
        syscall_nr(&mut a, SYS_READ);
        a.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        a.jcc(0x88, "fail"); // js fail
        a.raw(&[0x4D, 0x85, 0xC9]); // test r9, r9
        a.jcc(0x84, "nowr"); // jz nowr
        a.raw(&[0x49, 0x89, 0x01]); // mov [r9], rax
        a.label("nowr");
        a.raw(&[0x5F, 0x5E]); // pop rdi; pop rsi
        a.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]); // mov eax, 1; ret
        a.label("fail");
        a.raw(&[0x5F, 0x5E, 0x31, 0xC0, 0xC3]); // pop rdi; pop rsi; xor eax, eax; ret
        a.finish();
    }

    // ---- slot 10 : GetFileSize(rcx=fd, rdx=high_ptr) -> fstat st_size (offset 48)
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x81, 0xEC, 0xA8, 0x00, 0x00, 0x00]); // sub rsp, 168 (struct stat x86-64)
        a.raw(&[0x85, 0xD2]); // test edx, edx
        a.jcc(0x84, "nohigh"); // jz nohigh
        a.raw(&[0xC7, 0x02, 0x00, 0x00, 0x00, 0x00]); // mov dword [rdx], 0
        a.label("nohigh");
        a.raw(&[0x89, 0xCF]); // mov edi, ecx (fd)
        a.raw(&[0x48, 0x89, 0xE6]); // mov rsi, rsp
        syscall_nr(&mut a, SYS_FSTAT);
        a.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        a.jcc(0x88, "fail"); // js fail
        a.raw(&[0x48, 0x8B, 0x44, 0x24, 0x30]); // mov rax, [rsp+48] (st_size)
        a.raw(&[0x48, 0x81, 0xC4, 0xA8, 0x00, 0x00, 0x00]); // add rsp, 168
        a.raw(&[0x5F, 0x5E, 0xC3]); // pop rdi; pop rsi; ret
        a.label("fail");
        a.raw(&[0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov rax, -1
        a.raw(&[0x48, 0x81, 0xC4, 0xA8, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0xC3]); // add rsp,168; pop rdi; pop rsi; ret
        a.finish();
    }

    // ---- slot 11 : CloseHandle(rcx=fd) -> close
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x57]); // push rdi
        a.raw(&[0x89, 0xCF]); // mov edi, ecx
        syscall_nr(&mut a, SYS_CLOSE);
        a.raw(&[0x5F]); // pop rdi
        a.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3]); // mov eax, 1; ret
        a.finish();
    }

    // ---- slot 12 : GetFileAttributesA(rcx=path) -> newfstatat
    // Retourne 0x10 (répertoire), 0x20 (fichier), ou -1 (inexistant).
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x48, 0x81, 0xEC, 0xA8, 0x00, 0x00, 0x00]); // sub rsp, 168
        a.raw(&[0x48, 0x89, 0xCE]); // mov rsi, rcx (path)
        a.raw(&[0x48, 0xC7, 0xC7, 0x9C, 0xFF, 0xFF, 0xFF]); // mov rdi, -100 (AT_FDCWD)
        a.raw(&[0x48, 0x89, 0xE2]); // mov rdx, rsp (statbuf)
        a.raw(&[0x45, 0x31, 0xD2]); // xor r10d, r10d (flags = 0)
        syscall_nr(&mut a, SYS_NEWFSTATAT);
        a.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        a.jcc(0x88, "fail"); // js fail
        a.raw(&[0x8B, 0x44, 0x24, 0x18]); // mov eax, [rsp+24] (st_mode)
        a.raw(&[0x25, 0x00, 0xF0, 0x00, 0x00]); // and eax, 0xF000
        a.raw(&[0x3D, 0x00, 0x40, 0x00, 0x00]); // cmp eax, 0x4000 (S_IFDIR)
        a.jcc(0x85, "notdir"); // jne notdir
        a.raw(&[0xB8, 0x10, 0x00, 0x00, 0x00]); // mov eax, 0x10
        a.jmp("ret");
        a.label("notdir");
        a.raw(&[0xB8, 0x20, 0x00, 0x00, 0x00]); // mov eax, 0x20
        a.label("ret");
        a.raw(&[0x48, 0x81, 0xC4, 0xA8, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0xC3]); // add rsp,168; pop rdi; pop rsi; ret
        a.label("fail");
        a.raw(&[0xB8, 0xFF, 0xFF, 0xFF, 0xFF]); // mov eax, -1
        a.raw(&[0x48, 0x81, 0xC4, 0xA8, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0xC3]);
        a.finish();
    }

    // ---- slot 13 : GetEnvironmentVariableA(rcx=name, rdx=buf, r8=size)
    // Parcourt le tableau envp sauvegardé par _start ("NOM=valeur").
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x56, 0x57]); // push rsi; push rdi
        a.raw(&[0x4D, 0x89, 0xC3]); // mov r11, r8 (taille du buffer)
        a.raw(&[0x4D, 0x85, 0xDB]); // test r11, r11
        a.jcc(0x84, "notfound_mid"); // jz (taille nulle : rien à écrire)
        a.raw(&[0x49, 0xFF, 0xCB]); // dec r11 (place pour le NUL final)
        a.raw(&[0x48, 0x89, 0xD0]); // mov rax, rdx (buf)
        a.raw(&[0x49, 0x89, 0xC0]); // mov r8, rax  (r8 = buf)
        a.raw(&[0x49, 0x89, 0xC9]); // mov r9, rcx  (r9 = name)
        a.bss_rel(&[0x48, 0x8B, 0x35], LINUX_ENVP_OFF, &mut bss_fixups); // mov rsi, [rip+envp]
        a.label("envloop");
        a.raw(&[0x48, 0x8B, 0x3E]); // mov rdi, [rsi] (entrée "NOM=valeur")
        a.raw(&[0x48, 0x85, 0xFF]); // test rdi, rdi
        a.jcc(0x84, "notfound"); // jz notfound
        a.raw(&[0x4D, 0x89, 0xCA]); // mov r10, r9 (cur_name)
        a.raw(&[0x48, 0x89, 0xFA]); // mov rdx, rdi (cur_env)
        a.label("cmp");
        a.raw(&[0x41, 0x0F, 0xB6, 0x02]); // movzx eax, byte [r10]
        a.raw(&[0x85, 0xC0]); // test eax, eax
        a.jcc(0x84, "cmpend"); // jz cmpend
        a.raw(&[0x0F, 0xB6, 0x0A]); // movzx ecx, byte [rdx]
        a.raw(&[0x39, 0xC8]); // cmp eax, ecx
        a.jcc(0x85, "nextenv"); // jne nextenv
        a.raw(&[0x49, 0xFF, 0xC2]); // inc r10
        a.raw(&[0x48, 0xFF, 0xC2]); // inc rdx
        a.jmp("cmp");
        a.label("cmpend");
        a.raw(&[0x80, 0x3A, 0x3D]); // cmp byte [rdx], '='
        a.jcc(0x85, "nextenv"); // jne nextenv
        a.raw(&[0x48, 0xFF, 0xC2]); // inc rdx (saute '=')
        a.raw(&[0x31, 0xC9]); // xor ecx, ecx (len)
        a.label("cp");
        a.raw(&[0x0F, 0xB6, 0x02]); // movzx eax, byte [rdx]
        a.raw(&[0x85, 0xC0]); // test eax, eax
        a.jcc(0x84, "cpdone"); // jz cpdone
        a.raw(&[0x49, 0x3B, 0xCB]); // cmp rcx, r11 (borne : taille du buffer)
        a.jcc(0x83, "cpdone"); // jae cpdone
        a.raw(&[0x41, 0x88, 0x04, 0x08]); // mov [r8+rcx], al
        a.raw(&[0x48, 0xFF, 0xC1]); // inc rcx
        a.raw(&[0x48, 0xFF, 0xC2]); // inc rdx
        a.jmp("cp");
        a.label("cpdone");
        a.raw(&[0x41, 0xC6, 0x04, 0x08, 0x00]); // mov byte [r8+rcx], 0
        a.raw(&[0x48, 0x89, 0xC8]); // mov rax, rcx
        a.raw(&[0x5F, 0x5E, 0xC3]); // pop rdi; pop rsi; ret
        a.label("nextenv");
        a.raw(&[0x48, 0x83, 0xC6, 0x08]); // add rsi, 8
        a.jmp("envloop");
        a.label("notfound_mid");
        a.label("notfound");
        a.raw(&[0x31, 0xC0, 0x5F, 0x5E, 0xC3]); // xor eax, eax; pop rdi; pop rsi; ret
        a.finish();
    }

    // ---- slot 14 : DeleteFileA(rcx=path) -> unlink ; retourne 1 si ok
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x57]); // push rdi
        a.raw(&[0x48, 0x89, 0xCF]); // mov rdi, rcx
        syscall_nr(&mut a, SYS_UNLINK);
        a.raw(&[0x85, 0xC0]); // test eax, eax
        a.raw(&[0x0F, 0x94, 0xC0]); // sete al
        a.raw(&[0x0F, 0xB6, 0xC0]); // movzx eax, al
        a.raw(&[0x5F, 0xC3]); // pop rdi; ret
        a.finish();
    }

    // ---- slot 15 : GetModuleHandleA -> 0
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x31, 0xC0, 0xC3]); // xor eax, eax; ret
        a.finish();
    }

    // ---- slot 16 : SetConsoleOutputCP -> no-op (la sortie Linux est déjà en UTF-8)
    slot_offsets.push(code.len());
    {
        let mut a = Asm::new(code);
        a.raw(&[0x31, 0xC0, 0xC3]); // xor eax, eax; ret
        a.finish();
    }

    // ---- stub de repli pour les slots GUI (user32/gdi32/comdlg32) : retourne 0.
    let fallback_offset = code.len();
    code.extend_from_slice(&[0x31, 0xC0, 0xC3]);

    LinuxShims {
        slot_offsets,
        fallback_offset,
        bss_fixups,
    }
}

/// Construit l'image ELF64 finale.
/// `code` : code résolu (helpers + shims) ; `iat` : adresses absolues des 46 slots ;
/// `str_pool` : pool de chaînes (NUL-terminées) ; `bss_size` : taille du .bss.
pub fn build_elf(code: &[u8], iat: &[u64], str_pool: &[u8], bss_size: usize) -> Vec<u8> {
    let text_vsize = code.len();
    // .rdata (IAT + pool de chaînes) suit le code, aligné sur 16 octets.
    let rdata_off = (text_vsize + 15) & !15; // offset relatif au début du segment texte
    let iat_bytes = iat.len() * 8;
    let rdata_len = iat_bytes + str_pool.len();
    let bss_rel = rdata_off + ((rdata_len + 15) & !15);
    let bss_vaddr = ELF_TEXT_VADDR + bss_rel as u64;

    let file_rdata_off = ELF_TEXT_OFF + rdata_off;
    let file_len = file_rdata_off + rdata_len;
    let memsz = (bss_vaddr - ELF_IMAGE_BASE) as usize + ((bss_size + 0xFFF) & !0xFFF);

    let mut f = vec![0u8; file_len];

    // ---- En-tête ELF64 (64 octets)
    f[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    f[4] = 2; // ELFCLASS64
    f[5] = 1; // ELFDATA2LSB
    f[6] = 1; // EV_CURRENT
    f[7] = 0; // ELFOSABI_NONE (SYSV)
    f[16..18].copy_from_slice(&2u16.to_le_bytes()); // e_type = ET_EXEC
    f[18..20].copy_from_slice(&62u16.to_le_bytes()); // e_machine = EM_X86_64
    f[20..24].copy_from_slice(&1u32.to_le_bytes()); // e_version
    f[24..32].copy_from_slice(&ELF_TEXT_VADDR.to_le_bytes()); // e_entry
    f[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
    f[40..48].copy_from_slice(&0u64.to_le_bytes()); // e_shoff
    f[48..52].copy_from_slice(&0u32.to_le_bytes()); // e_flags
    f[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    f[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    f[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum
    f[58..60].copy_from_slice(&64u16.to_le_bytes()); // e_shentsize
    f[60..62].copy_from_slice(&0u16.to_le_bytes()); // e_shnum
    f[62..64].copy_from_slice(&0u16.to_le_bytes()); // e_shstrndx

    // ---- Program header (56 octets) : un seul PT_LOAD RWX
    let p = 64usize;
    f[p..p + 4].copy_from_slice(&1u32.to_le_bytes()); // p_type = PT_LOAD
    f[p + 4..p + 8].copy_from_slice(&7u32.to_le_bytes()); // p_flags = R|W|X
    f[p + 8..p + 16].copy_from_slice(&0u64.to_le_bytes()); // p_offset
    f[p + 16..p + 24].copy_from_slice(&ELF_IMAGE_BASE.to_le_bytes()); // p_vaddr
    f[p + 24..p + 32].copy_from_slice(&ELF_IMAGE_BASE.to_le_bytes()); // p_paddr
    f[p + 32..p + 40].copy_from_slice(&(file_len as u64).to_le_bytes()); // p_filesz
    f[p + 40..p + 48].copy_from_slice(&(memsz as u64).to_le_bytes()); // p_memsz
    f[p + 48..p + 56].copy_from_slice(&0x1000u64.to_le_bytes()); // p_align

    // ---- Code
    f[ELF_TEXT_OFF..ELF_TEXT_OFF + code.len()].copy_from_slice(code);

    // ---- .rdata : IAT (adresses absolues) puis pool de chaînes
    for (slot, addr) in iat.iter().enumerate() {
        let o = file_rdata_off + slot * 8;
        f[o..o + 8].copy_from_slice(&addr.to_le_bytes());
    }
    f[file_rdata_off + iat_bytes..file_rdata_off + iat_bytes + str_pool.len()]
        .copy_from_slice(str_pool);

    f
}
