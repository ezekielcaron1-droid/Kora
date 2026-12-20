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
pub const ELF_TEXT_OFF: usize = 0x1000;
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

/// Trampoline ABI Win64 -> SysV pour une fonction `extern "C"` a `n` parametres (0..=6).
/// Le codegen Kora passe les arguments selon l'ABI Win64 (rcx, rdx, r8, r9, puis pile
/// [rsp+32], [rsp+40] avant l'appel) ; la fonction C cible attend l'ABI SysV
/// (rdi, rsi, rdx, rcx, r8, r9). Le `jmp [rip+disp32]` vers le GOT suit le trampoline.
pub fn emit_abi_trampoline(code: &mut Vec<u8>, nparams: usize) {
    // Pile a l'entree : [rsp] = adresse de retour, [rsp+40] = arg4, [rsp+48] = arg5.
    // r10/r11 sont volatils en SysV : utilisables comme temporaires.
    if nparams >= 5 {
        // mov r10, [rsp+40]
        code.extend_from_slice(&[0x4C, 0x8B, 0x54, 0x24, 0x28]);
    }
    if nparams >= 6 {
        // mov r11, [rsp+48]
        code.extend_from_slice(&[0x4C, 0x8B, 0x5C, 0x24, 0x30]);
    }
    match nparams {
        0 => {}
        1 => {
            // mov rdi, rcx
            code.extend_from_slice(&[0x48, 0x89, 0xCF]);
        }
        2 => {
            // mov rdi, rcx ; mov rsi, rdx
            code.extend_from_slice(&[0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6]);
        }
        3 => {
            // mov rdi, rcx ; mov rsi, rdx ; mov rdx, r8
            code.extend_from_slice(&[0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2]);
        }
        4 => {
            // mov rdi, rcx ; mov rsi, rdx ; mov rdx, r8 ; mov rcx, r9
            code.extend_from_slice(&[
                0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2, 0x4C, 0x89, 0xC9,
            ]);
        }
        5 => {
            // + mov r8, r10
            code.extend_from_slice(&[
                0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2, 0x4C, 0x89, 0xC9, 0x4D,
                0x89, 0xD0,
            ]);
        }
        _ => {
            // + mov r9, r11
            code.extend_from_slice(&[
                0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2, 0x4C, 0x89, 0xC9, 0x4D,
                0x89, 0xD0, 0x4D, 0x89, 0xD9,
            ]);
        }
    }
}

fn align_up_usize(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}

/// Hachage SysV (DT_HASH) : obligatoire pour que ld.so (glibc) retrouve les symboles
/// importes quand DT_GNU_HASH est absent.
fn elf_sysv_hash(name: &[u8]) -> u32 {
    let mut h: u32 = 0;
    for &b in name {
        h = (h << 4).wrapping_add(b as u32);
        let g = h & 0xf000_0000;
        if g != 0 {
            h ^= g >> 24;
        }
        h &= !g;
    }
    h
}

/// Construit l'image ELF64 dynamique (ET_EXEC) des programmes utilisant `extern "C"`.
/// Un seul PT_LOAD RWX (offset 0, couvre tout le fichier), plus PT_PHDR, PT_INTERP
/// (`/lib64/ld-linux-x86-64.so.2`), PT_DYNAMIC et PT_GNU_STACK.
/// `.rdata` = IAT (adresses absolues) + GOT (rempli par ld.so via R_X86_64_GLOB_DAT) +
/// pool de chaines ; les tables dynamiques (.dynstr, .dynsym, DT_HASH, .rela, .dynamic)
/// suivent dans le meme segment.
/// `got_off` : offset du GOT dans `.rdata` (= taille de l'IAT) ; `dyn_names[0]` = "exit"
/// (slot 0) et `dyn_names[1 + i]` = symbole de l'extern i (slot TOTAL_IMPORTS + i).
pub fn build_elf_dynamic(
    code: &[u8],
    iat: &[u64],
    str_pool: &[u8],
    bss_size: usize,
    got_off: usize,
    dyn_names: &[String],
) -> Vec<u8> {
    let text_vsize = code.len();
    let rdata_off = align_up_usize(text_vsize, 16);
    let iat_bytes = iat.len() * 8;
    let got_bytes = dyn_names.len() * 8;
    let str_pool_off = got_off + got_bytes;
    let rdata_len = str_pool_off + str_pool.len();
    let rdata_vaddr = ELF_TEXT_VADDR + rdata_off as u64;
    let bss_rel = rdata_off + align_up_usize(rdata_len.max(1), 16);
    let bss_vaddr = ELF_TEXT_VADDR + bss_rel as u64;
    let memsz = (bss_vaddr - ELF_IMAGE_BASE) as usize + ((bss_size + 0xFFF) & !0xFFF);
    let file_rdata_off = ELF_TEXT_OFF + rdata_off;

    // ---- .dynstr : [0]["libc.so.6"]["libm.so.6"][symboles...][interpreteur]
    let mut dynstr: Vec<u8> = vec![0];
    let mut add_str = |s: &str| -> usize {
        let o = dynstr.len();
        dynstr.extend_from_slice(s.as_bytes());
        dynstr.push(0);
        o
    };
    let off_libc = add_str("libc.so.6");
    let off_libm = add_str("libm.so.6");
    let mut sym_name_offs: Vec<usize> = Vec::with_capacity(dyn_names.len());
    for n in dyn_names {
        sym_name_offs.push(add_str(n));
    }
    let off_interp = add_str("/lib64/ld-linux-x86-64.so.2");

    let nsyms = dyn_names.len() + 1; // index 0 = symbole nul
    let dynstr_off = align_up_usize(file_rdata_off + rdata_len, 8);
    let dynstr_vaddr = ELF_IMAGE_BASE + dynstr_off as u64;
    let dynsym_off = align_up_usize(dynstr_off + dynstr.len(), 8);
    let dynsym_vaddr = ELF_IMAGE_BASE + dynsym_off as u64;
    let dynsym_len = nsyms * 24;
    let hash_off = align_up_usize(dynsym_off + dynsym_len, 8);
    let hash_vaddr = ELF_IMAGE_BASE + hash_off as u64;
    let nbucket = nsyms;
    let nchain = nsyms;
    let hash_len = 8 + 4 * nbucket + 4 * nchain;
    let rela_off = align_up_usize(hash_off + hash_len, 8);
    let rela_vaddr = ELF_IMAGE_BASE + rela_off as u64;
    let rela_len = dyn_names.len() * 24;
    let dynamic_off = align_up_usize(rela_off + rela_len, 8);
    let dynamic_vaddr = ELF_IMAGE_BASE + dynamic_off as u64;
    let dynamic_len = 12 * 16;
    let interp_off = dynamic_off + dynamic_len;
    let file_len = interp_off + 28 + 1;

    // ---- .dynsym (st_info = STB_GLOBAL | STT_FUNC, st_shndx = SHN_UNDEF)
    let mut dynsym = vec![0u8; dynsym_len];
    for (i, &noff) in sym_name_offs.iter().enumerate() {
        let o = (i + 1) * 24;
        dynsym[o..o + 4].copy_from_slice(&(noff as u32).to_le_bytes());
        dynsym[o + 4] = 0x12;
        dynsym[o + 5] = 0;
        // st_shndx (o+6..o+8) = 0 (SHN_UNDEF), st_value/st_size = 0
    }

    // ---- DT_HASH (SysV)
    let mut hash = Vec::with_capacity(hash_len);
    hash.extend_from_slice(&(nbucket as u32).to_le_bytes());
    hash.extend_from_slice(&(nchain as u32).to_le_bytes());
    let mut buckets = vec![0u32; nbucket];
    let mut chains = vec![0u32; nchain];
    for (i, n) in dyn_names.iter().enumerate() {
        let si = i + 1;
        let b = (elf_sysv_hash(n.as_bytes()) % nbucket as u32) as usize;
        chains[si] = buckets[b];
        buckets[b] = si as u32;
    }
    for v in &buckets {
        hash.extend_from_slice(&v.to_le_bytes());
    }
    for v in &chains {
        hash.extend_from_slice(&v.to_le_bytes());
    }

    // ---- .rela : R_X86_64_GLOB_DAT (6) sur chaque emplacement GOT
    let mut rela = Vec::with_capacity(rela_len);
    let got_vaddr = rdata_vaddr + got_off as u64;
    for i in 0..dyn_names.len() {
        let r_offset = got_vaddr + (i as u64) * 8;
        let r_info = (((i + 1) as u64) << 32) | 6u64;
        rela.extend_from_slice(&r_offset.to_le_bytes());
        rela.extend_from_slice(&r_info.to_le_bytes());
        rela.extend_from_slice(&0u64.to_le_bytes());
    }

    // ---- .dynamic
    let mut dynamic: Vec<(i64, u64)> = Vec::new();
    dynamic.push((1, off_libc as u64)); // DT_NEEDED libc.so.6
    dynamic.push((1, off_libm as u64)); // DT_NEEDED libm.so.6
    dynamic.push((4, hash_vaddr)); // DT_HASH
    dynamic.push((5, dynstr_vaddr)); // DT_STRTAB
    dynamic.push((6, dynsym_vaddr)); // DT_SYMTAB
    dynamic.push((10, dynstr.len() as u64)); // DT_STRSZ
    dynamic.push((11, 24)); // DT_SYMENT
    dynamic.push((7, rela_vaddr)); // DT_RELA
    dynamic.push((8, rela_len as u64)); // DT_RELASZ
    dynamic.push((9, 24)); // DT_RELAENT
    dynamic.push((0x6ffffffb, 0x08000000)); // DT_FLAGS_1 = DF_1_NOW
    dynamic.push((0, 0)); // DT_NULL (12 entrees = dynamic_len)

    // ---- En-tete ELF64
    let mut f = vec![0u8; file_len];
    f[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    f[4] = 2; // ELFCLASS64
    f[5] = 1; // ELFDATA2LSB
    f[6] = 1; // EV_CURRENT
    f[7] = 0; // ELFOSABI_NONE
    f[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    f[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
    f[20..24].copy_from_slice(&1u32.to_le_bytes());
    f[24..32].copy_from_slice(&ELF_TEXT_VADDR.to_le_bytes()); // e_entry
    f[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
    f[40..48].copy_from_slice(&0u64.to_le_bytes()); // e_shoff
    f[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    let phnum: u16 = 5;
    f[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    f[56..58].copy_from_slice(&phnum.to_le_bytes()); // e_phnum
    f[58..60].copy_from_slice(&64u16.to_le_bytes());
    f[60..62].copy_from_slice(&0u16.to_le_bytes());
    f[62..64].copy_from_slice(&0u16.to_le_bytes());

    let mut ph_off = 64usize;
    let mut put_ph = |ty: u32, flags: u32, off: u64, vaddr: u64, filesz: u64, memsz: u64, align: u64| {
        let p = ph_off;
        f[p..p + 4].copy_from_slice(&ty.to_le_bytes());
        f[p + 4..p + 8].copy_from_slice(&flags.to_le_bytes());
        f[p + 8..p + 16].copy_from_slice(&off.to_le_bytes());
        f[p + 16..p + 24].copy_from_slice(&vaddr.to_le_bytes());
        f[p + 24..p + 32].copy_from_slice(&vaddr.to_le_bytes());
        f[p + 32..p + 40].copy_from_slice(&filesz.to_le_bytes());
        f[p + 40..p + 48].copy_from_slice(&memsz.to_le_bytes());
        f[p + 48..p + 56].copy_from_slice(&align.to_le_bytes());
        ph_off += 56;
    };
    let ph_bytes = phnum as u64 * 56;
    // PT_PHDR : la table des en-tetes de programme elle-meme
    put_ph(6, 4, 64, ELF_IMAGE_BASE + 64, ph_bytes, ph_bytes, 8);
    // PT_INTERP : /lib64/ld-linux-x86-64.so.2
    put_ph(
        3,
        4,
        interp_off as u64,
        ELF_IMAGE_BASE + interp_off as u64,
        28,
        28,
        1,
    );
    // PT_LOAD unique RWX couvrant tout le fichier (offset 0, vaddr = base)
    put_ph(
        1,
        7,
        0,
        ELF_IMAGE_BASE,
        file_len as u64,
        memsz as u64,
        0x1000,
    );
    // PT_DYNAMIC
    put_ph(
        2,
        6,
        dynamic_off as u64,
        dynamic_vaddr,
        dynamic_len as u64,
        dynamic_len as u64,
        8,
    );
    // PT_GNU_STACK (non executable)
    put_ph(0x6474_e551, 6, 0, 0, 0, 0, 16);

    // ---- Code
    f[ELF_TEXT_OFF..ELF_TEXT_OFF + code.len()].copy_from_slice(code);

    // ---- .rdata : IAT + GOT (zero) + pool de chaines
    for (slot, addr) in iat.iter().enumerate() {
        let o = file_rdata_off + slot * 8;
        f[o..o + 8].copy_from_slice(&addr.to_le_bytes());
    }
    let str_off = file_rdata_off + str_pool_off;
    f[str_off..str_off + str_pool.len()].copy_from_slice(str_pool);

    // ---- Tables dynamiques
    f[dynstr_off..dynstr_off + dynstr.len()].copy_from_slice(&dynstr);
    f[dynsym_off..dynsym_off + dynsym.len()].copy_from_slice(&dynsym);
    f[hash_off..hash_off + hash.len()].copy_from_slice(&hash);
    f[rela_off..rela_off + rela.len()].copy_from_slice(&rela);
    for (i, (tag, val)) in dynamic.iter().enumerate() {
        let o = dynamic_off + i * 16;
        f[o..o + 8].copy_from_slice(&tag.to_le_bytes());
        f[o + 8..o + 16].copy_from_slice(&val.to_le_bytes());
    }
    f[interp_off..interp_off + 28].copy_from_slice(b"/lib64/ld-linux-x86-64.so.2\0");

    f
}

// ===========================================================================
// Symboles de debug (DWARF v4 + .symtab), emis uniquement avec `kora build -g`.
// Les sections ajoutees sont non-ALLOC : elles suivent les donnees existantes
// (PT_LOAD et p_filesz/inchangés) et ne sont jamais chargees en memoire.
// ===========================================================================

/// Donnees de debug fournies par le codegen.
pub struct ElfDebug<'a> {
    /// Chemin du fichier source (DW_AT_name).
    pub file: &'a str,
    /// (nom, offset dans .text, taille) de chaque fonction Kora.
    pub funcs: &'a [(String, usize, usize)],
    /// (offset dans .text, ligne source 1-based) de chaque statement.
    pub lines: &'a [(usize, u32)],
}

fn uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && b & 0x40 == 0) || (v == -1 && b & 0x40 != 0);
        out.push(if done { b } else { b | 0x80 });
        if done {
            break;
        }
    }
}

/// Nom de fichier seul (DW_AT_name) : dernier composant du chemin.
fn debug_basename(file: &str) -> String {
    let norm = file.replace('\\', "/");
    norm.rsplit('/').next().unwrap_or("").to_string()
}

/// `.debug_abbrev` : un seul DIE (DW_TAG_compile_unit, sans enfants).
fn build_debug_abbrev() -> Vec<u8> {
    let mut o = Vec::new();
    uleb(&mut o, 1); // code d'abbreviation
    uleb(&mut o, 0x11); // DW_TAG_compile_unit
    o.push(0); // DW_CHILDREN_no
    for (at, form) in [
        (0x03u64, 0x08u64), // DW_AT_name, DW_FORM_string
        (0x1b, 0x08),       // DW_AT_comp_dir, DW_FORM_string
        (0x11, 0x01),       // DW_AT_low_pc, DW_FORM_addr
        (0x12, 0x01),       // DW_AT_high_pc, DW_FORM_addr (absolu)
        (0x10, 0x17),       // DW_AT_stmt_list, DW_FORM_sec_offset
    ] {
        uleb(&mut o, at);
        uleb(&mut o, form);
    }
    uleb(&mut o, 0);
    uleb(&mut o, 0);
    uleb(&mut o, 0); // fin des abbreviations
    o
}

/// `.debug_info` (DWARF v4) : une unite de compilation sans enfants.
fn build_debug_info(dbg: &ElfDebug, text_vaddr: u64, text_size: usize) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&4u16.to_le_bytes()); // version
    body.extend_from_slice(&0u32.to_le_bytes()); // debug_abbrev_offset
    body.push(8); // address_size
    uleb(&mut body, 1); // DW_TAG_compile_unit
    let name = debug_basename(dbg.file);
    body.extend_from_slice(name.as_bytes());
    body.push(0);
    body.extend_from_slice(b".\0"); // comp_dir
    body.extend_from_slice(&text_vaddr.to_le_bytes()); // low_pc
    body.extend_from_slice(&(text_vaddr + text_size as u64).to_le_bytes()); // high_pc
    body.extend_from_slice(&0u32.to_le_bytes()); // stmt_list (offset dans .debug_line)
    let mut o = Vec::with_capacity(body.len() + 4);
    o.extend_from_slice(&(body.len() as u32).to_le_bytes());
    o.extend_from_slice(&body);
    o
}

/// `.debug_line` (DWARF v4) : programme d'etat ligne par ligne.
fn build_debug_line(dbg: &ElfDebug, text_vaddr: u64) -> Vec<u8> {
    // ---- En-tete du programme
    let mut hdr = Vec::new();
    hdr.push(1); // minimum_instruction_length
    hdr.push(1); // maximum_operations_per_instruction
    hdr.push(1); // default_is_stmt
    hdr.push((-5i8) as u8); // line_base
    hdr.push(14); // line_range
    hdr.push(13); // opcode_base
    hdr.extend_from_slice(&[0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1]); // standard_opcode_lengths
    hdr.push(0); // include_directories : termine (repertoire courant)
    let name = debug_basename(dbg.file);
    hdr.extend_from_slice(name.as_bytes());
    hdr.push(0);
    uleb(&mut hdr, 0); // dir index
    uleb(&mut hdr, 0); // mtime
    uleb(&mut hdr, 0); // size
    hdr.push(0); // file_names : termine

    // ---- Programme
    let mut prog = Vec::new();
    prog.push(0); // DW_LNE_set_address
    uleb(&mut prog, 9);
    prog.push(0x02); // DW_LNE_set_address
    prog.extend_from_slice(&text_vaddr.to_le_bytes());
    let mut rows: Vec<(usize, u32)> = dbg.lines.to_vec();
    rows.sort_by_key(|&(off, line)| (off, line));
    let mut prev_off = 0usize;
    let mut prev_line = 1i64;
    let mut any = false;
    for (off, line) in rows {
        let l = line as i64;
        if off == prev_off && l == prev_line {
            continue;
        }
        prog.push(0x02); // DW_LNS_advance_pc
        uleb(&mut prog, (off - prev_off) as u64);
        if l != prev_line {
            prog.push(0x03); // DW_LNS_advance_line
            sleb(&mut prog, l - prev_line);
        }
        prog.push(0x01); // DW_LNS_copy
        prev_off = off;
        prev_line = l;
        any = true;
    }
    let _ = any;
    // Etend la derniere ligne jusqu'a la fin de la derniere fonction : la sequence doit
    // couvrir le code de la derniere instruction jusqu'a end_sequence.
    let end_off = dbg
        .funcs
        .iter()
        .map(|(_, off, size)| off + size)
        .max()
        .unwrap_or(0);
    if end_off > prev_off {
        prog.push(0x02); // DW_LNS_advance_pc
        uleb(&mut prog, (end_off - prev_off) as u64);
    }
    prog.push(0); // DW_LNE_end_sequence
    uleb(&mut prog, 1);
    prog.push(0x01);

    let mut body = Vec::new();
    body.extend_from_slice(&4u16.to_le_bytes()); // version
    body.extend_from_slice(&(hdr.len() as u32).to_le_bytes()); // header_length
    body.extend_from_slice(&hdr);
    body.extend_from_slice(&prog);
    let mut o = Vec::with_capacity(body.len() + 4);
    o.extend_from_slice(&(body.len() as u32).to_le_bytes());
    o.extend_from_slice(&body);
    o
}

/// `.symtab` + `.strtab` : symbole nul puis une entree STT_FUNC par fonction.
fn build_symtab(dbg: &ElfDebug, text_vaddr: u64) -> (Vec<u8>, Vec<u8>) {
    let mut strtab = vec![0u8];
    let mut symtab = vec![0u8; 24]; // symbole 0 (nul)
    for (name, off, size) in dbg.funcs {
        let name_off = strtab.len() as u32;
        strtab.extend_from_slice(name.as_bytes());
        strtab.push(0);
        symtab.extend_from_slice(&name_off.to_le_bytes()); // st_name
        symtab.push(0x12); // st_info : STB_GLOBAL | STT_FUNC
        symtab.push(0); // st_other
        symtab.extend_from_slice(&1u16.to_le_bytes()); // st_shndx : .text
        symtab.extend_from_slice(&(text_vaddr + *off as u64).to_le_bytes()); // st_value
        symtab.extend_from_slice(&(*size as u64).to_le_bytes()); // st_size
    }
    (symtab, strtab)
}

fn align8(v: &mut Vec<u8>) -> usize {
    while v.len() % 8 != 0 {
        v.push(0);
    }
    v.len()
}

/// Ajoute les sections de debug et la table des en-tetes de sections a une image ELF
/// existante. Retourne un nouveau fichier ; l'original n'est pas modifie.
#[allow(clippy::too_many_arguments)]
pub fn append_debug_sections(
    orig: &[u8],
    text_vaddr: u64,
    text_off: usize,
    text_size: usize,
    rdata_vaddr: u64,
    rdata_off: usize,
    rdata_size: usize,
    bss_vaddr: u64,
    bss_size: usize,
    dbg: &ElfDebug,
) -> Vec<u8> {
    let mut f = orig.to_vec();
    align8(&mut f);

    // ---- Contenus des sections
    let abbrev = build_debug_abbrev();
    let info = build_debug_info(dbg, text_vaddr, text_size);
    let line = build_debug_line(dbg, text_vaddr);
    let (symtab, strtab) = build_symtab(dbg, text_vaddr);

    let off_abbrev = f.len();
    f.extend_from_slice(&abbrev);
    let off_info = f.len();
    f.extend_from_slice(&info);
    let off_line = f.len();
    f.extend_from_slice(&line);
    align8(&mut f);
    let off_symtab = f.len();
    f.extend_from_slice(&symtab);
    let off_strtab = f.len();
    f.extend_from_slice(&strtab);

    // ---- .shstrtab : noms des sections
    let mut shstrtab = vec![0u8];
    let mut name_off = |s: &str, tab: &mut Vec<u8>| -> u32 {
        let o = tab.len() as u32;
        tab.extend_from_slice(s.as_bytes());
        tab.push(0);
        o
    };
    let n_text = name_off(".text", &mut shstrtab);
    let n_rdata = name_off(".rdata", &mut shstrtab);
    let n_bss = name_off(".bss", &mut shstrtab);
    let n_abbrev = name_off(".debug_abbrev", &mut shstrtab);
    let n_info = name_off(".debug_info", &mut shstrtab);
    let n_line = name_off(".debug_line", &mut shstrtab);
    let n_symtab = name_off(".symtab", &mut shstrtab);
    let n_strtab = name_off(".strtab", &mut shstrtab);
    let n_shstrtab = name_off(".shstrtab", &mut shstrtab);
    let off_shstrtab = f.len();
    f.extend_from_slice(&shstrtab);
    align8(&mut f);

    // ---- Table des en-tetes de sections (10 entrees : NULL + 9 sections)
    let shoff = f.len();
    struct Shdr {
        name: u32,
        ty: u32,
        flags: u64,
        addr: u64,
        off: u64,
        size: u64,
        link: u32,
        info: u32,
        align: u64,
        entsize: u64,
    }
    let shdrs = [
        Shdr { name: 0, ty: 0, flags: 0, addr: 0, off: 0, size: 0, link: 0, info: 0, align: 0, entsize: 0 },
        Shdr { name: n_text, ty: 1, flags: 0x6, addr: text_vaddr, off: text_off as u64, size: text_size as u64, link: 0, info: 0, align: 16, entsize: 0 },
        Shdr { name: n_rdata, ty: 1, flags: 0x2, addr: rdata_vaddr, off: rdata_off as u64, size: rdata_size as u64, link: 0, info: 0, align: 16, entsize: 0 },
        Shdr { name: n_bss, ty: 8, flags: 0x3, addr: bss_vaddr, off: bss_vaddr - ELF_IMAGE_BASE, size: bss_size as u64, link: 0, info: 0, align: 16, entsize: 0 },
        Shdr { name: n_abbrev, ty: 1, flags: 0, addr: 0, off: off_abbrev as u64, size: abbrev.len() as u64, link: 0, info: 0, align: 1, entsize: 0 },
        Shdr { name: n_info, ty: 1, flags: 0, addr: 0, off: off_info as u64, size: info.len() as u64, link: 0, info: 0, align: 1, entsize: 0 },
        Shdr { name: n_line, ty: 1, flags: 0, addr: 0, off: off_line as u64, size: line.len() as u64, link: 0, info: 0, align: 1, entsize: 0 },
        Shdr { name: n_symtab, ty: 2, flags: 0, addr: 0, off: off_symtab as u64, size: symtab.len() as u64, link: 8, info: 1, align: 8, entsize: 24 },
        Shdr { name: n_strtab, ty: 3, flags: 0, addr: 0, off: off_strtab as u64, size: strtab.len() as u64, link: 0, info: 0, align: 1, entsize: 0 },
        Shdr { name: n_shstrtab, ty: 3, flags: 0, addr: 0, off: off_shstrtab as u64, size: shstrtab.len() as u64, link: 0, info: 0, align: 1, entsize: 0 },
    ];
    for sh in &shdrs {
        f.extend_from_slice(&sh.name.to_le_bytes());
        f.extend_from_slice(&sh.ty.to_le_bytes());
        f.extend_from_slice(&sh.flags.to_le_bytes());
        f.extend_from_slice(&sh.addr.to_le_bytes());
        f.extend_from_slice(&sh.off.to_le_bytes());
        f.extend_from_slice(&sh.size.to_le_bytes());
        f.extend_from_slice(&sh.link.to_le_bytes());
        f.extend_from_slice(&sh.info.to_le_bytes());
        f.extend_from_slice(&sh.align.to_le_bytes());
        f.extend_from_slice(&sh.entsize.to_le_bytes());
    }

    // ---- En-tete ELF : e_shoff, e_shnum, e_shstrndx
    f[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
    f[60..62].copy_from_slice(&(shdrs.len() as u16).to_le_bytes());
    f[62..64].copy_from_slice(&9u16.to_le_bytes());
    f
}
