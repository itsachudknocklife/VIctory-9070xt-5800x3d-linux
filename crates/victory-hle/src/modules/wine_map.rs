//! Under Wine: the title's physical pages shown by the host kernel's own
//! `mmap`, not as views (`VICTORY_WINE_MAP=0`: views in placeholders, as on
//! Windows). Read by `xmem`.
//!
//! The title shows its pages one 64 KiB view at a time, 3,000 to 5,500
//! mapping calls a second in the world, with 50,000 and more views there.
//! Wine's server keeps a process's views in a list and walks all of it for
//! every view mapped (`is_valid_view_addr`) and most of it for every view
//! unmapped (`find_mapped_view`), while the calling thread holds the one lock
//! of the address space that every fault, protection change, query and
//! write-watch asking of the process takes too (ntdll's `virtual_mutex`). A
//! map and unmap of one view took 7 microseconds with no other view there,
//! 253 with 60,000 and 498 with 120,000 (`tests/fixtures/wine-bench`); in the
//! title's first scene the calls took 800 to 1,000 ms of every second, the
//! server ran at 80 % of a processor and the whole process at under two
//! (runs 9 and 10, `docs/linux-wine.md`).
//!
//! Here the server is not asked. Where the host would have a placeholder the
//! reservation is a plain one ([`Spaces`]); a page is shown by mapping the
//! section's file there with `mmap` (the descriptor is the server's own, from
//! `wine_server_handle_to_fd`: the same pages as any view of the section)
//! and then committing the range, which under Wine changes its books and the
//! protection and nothing else; it is taken away by decommitting, which maps
//! fresh inaccessible memory there. Protection changes, queries and faults
//! go through Wine as before; a query says such a page is private memory,
//! not a view, so the GPU side is told where these reservations are
//! (`victory_gpu::title_view_space`).
//!
//! `mmap` is the C library's, found in this process: Wine lets system calls
//! through only from there (syscall user dispatch; one made from our own code
//! would be taken for a Windows one).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{LazyLock, Mutex};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_WRITE, MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE,
    MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_NOACCESS,
    PAGE_READONLY, PAGE_READWRITE, SEC_COMMIT, UnmapViewOfFile, VirtualAlloc, VirtualFree,
    VirtualProtect, VirtualQuery,
};

type Mmap = unsafe extern "sysv64" fn(*mut c_void, usize, i32, i32, i32, i64) -> *mut c_void;
type Close = unsafe extern "sysv64" fn(i32) -> i32;
type HandleToFd = unsafe extern "C" fn(HANDLE, u32, *mut i32, *mut u32) -> i32;
/// The C library's `syscall`: the number, then the call's arguments.
type Syscall = unsafe extern "sysv64" fn(i64, i64, i64, i64, i64, i64, i64) -> i64;

const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;
const MAP_SHARED: i32 = 1;
const MAP_PRIVATE: i32 = 2;
const MAP_FIXED: i32 = 0x10;
const MAP_ANONYMOUS: i32 = 0x20;
const MAP_NORESERVE: i32 = 0x4000;

struct Direct {
    mmap: Mmap,
    close: Close,
    handle_to_fd: HandleToFd,
    /// For asking the host kernel about written pages ([`scan_start`]); a C
    /// library without it shows pages all the same.
    syscall: Option<Syscall>,
}

/// What is needed, if all of it is there and a page shown this way reads and
/// writes the section's bytes ([`probe`]).
static DIRECT: LazyLock<Option<Direct>> = LazyLock::new(|| {
    if !super::xmem::on_wine() {
        return None;
    }
    // Read here: `VICTORY_WINE_MAP=0` shows pages as views, through Wine's server.
    if std::env::var_os("VICTORY_WINE_MAP").is_some_and(|v| v == "0") {
        tracing::info!("title pages are shown as views in placeholders (VICTORY_WINE_MAP=0)");
        return None;
    }
    match find().and_then(|direct| probe(&direct).map(|()| direct)) {
        Ok(direct) => {
            tracing::info!(
                "title pages are shown with the host's mmap, beside Wine's server (VICTORY_WINE_MAP=0: as views)"
            );
            scan_start(&direct);
            Some(direct)
        }
        Err(why) => {
            tracing::warn!(
                why,
                "title pages are shown as views in placeholders: the host's mmap cannot be used"
            );
            None
        }
    }
});

/// Whether pages are shown this way.
pub(crate) fn on() -> bool {
    DIRECT.is_some()
}

/// A file of the host's, by its path there.
fn host_file(path: &str) -> std::io::Result<Vec<u8>> {
    // (Wine's name for a host path whatever the prefix's drives; then the usual drive.)
    std::fs::read(format!(r"\\?\unix{}", path.replace('/', "\\")))
        .or_else(|_| std::fs::read(format!("Z:{}", path.replace('/', "\\"))))
}

/// A folder of the host's, by its path there: its entries' names.
fn host_folder(path: &str) -> Vec<String> {
    let names = |folder: String| -> Option<Vec<String>> {
        Some(
            std::fs::read_dir(folder)
                .ok()?
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .collect(),
        )
    };
    names(format!(r"\\?\unix{}", path.replace('/', "\\")))
        .or_else(|| names(format!("Z:{}", path.replace('/', "\\"))))
        .unwrap_or_default()
}

/// This process's memory map as the host has it (`/proc/<pid>/maps`).
///
/// Wine's server opens the files, so `/proc/self` is the server; and nothing
/// tells a Windows program its host process. A file of our own is mapped,
/// and the process that has it in its map is this one.
fn own_maps() -> Result<String, &'static str> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Memory::FILE_MAP_READ;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.subsec_nanos());
    let name = format!("victory-wine-map-{}-{nanos:08x}.tmp", std::process::id());
    let path = std::env::temp_dir().join(&name);
    std::fs::write(&path, [0u8; 4096]).map_err(|_| "the marker file was not written")?;
    let found = (|| {
        let file = std::fs::File::open(&path).map_err(|_| "the marker file was not opened")?;
        // SAFETY: a read-only mapping of a file of ours, and a view of it, both let go below.
        let (section, view) = unsafe {
            let section = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null(),
                PAGE_READONLY,
                0,
                0,
                std::ptr::null(),
            );
            (
                section,
                if section.is_null() {
                    std::ptr::null_mut()
                } else {
                    MapViewOfFile(section, FILE_MAP_READ, 0, 0, 0).Value
                },
            )
        };
        let own = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let processes: Vec<String> = host_folder("/proc")
            .into_iter()
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
            .collect();
        let maps_of = |pid: &String| {
            host_file(&format!("/proc/{pid}/maps"))
                .ok()
                .map(|m| String::from_utf8_lossy(&m).into_owned())
        };
        let ours = |pid: &String| maps_of(pid).filter(|maps| maps.contains(&name));
        // Those that run our program first; then any.
        let named = |pid: &&String| {
            host_file(&format!("/proc/{pid}/cmdline"))
                .is_ok_and(|c| String::from_utf8_lossy(&c).contains(&own))
        };
        let found = if view.is_null() {
            Err("the marker file was not mapped")
        } else {
            processes
                .iter()
                .filter(named)
                .find_map(ours)
                .or_else(|| processes.iter().find_map(ours))
                .ok_or("this process was not found in the host's /proc")
        };
        // SAFETY: ours, from above.
        unsafe {
            if !view.is_null() {
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view });
            }
            if !section.is_null() {
                CloseHandle(section);
            }
        }
        found
    })();
    let _ = std::fs::remove_file(&path);
    found
}

/// One line of `/proc/<pid>/maps`: start, end, executable, file offset, path.
fn mapping(line: &str) -> Option<(usize, usize, bool, usize, &str)> {
    let mut parts = line.splitn(6, ' ');
    let (range, perms, offset) = (parts.next()?, parts.next()?, parts.next()?);
    let path = parts.nth(2)?.trim();
    let (start, end) = range.split_once('-')?;
    Some((
        usize::from_str_radix(start, 16).ok()?,
        usize::from_str_radix(end, 16).ok()?,
        perms.contains('x'),
        usize::from_str_radix(offset, 16).ok()?,
        path,
    ))
}

/// For tests: whether one mapping of the process's own, with no file behind
/// it, holds all of `[at, at + len)`, by the host's list of mappings (`None`:
/// the list could not be read).
#[cfg(test)]
pub(crate) fn one_own_mapping(at: usize, len: usize) -> Option<bool> {
    let maps = own_maps().ok()?;
    Some(
        maps.lines()
            .filter_map(mapping)
            .any(|(start, end, _, _, path)| start <= at && at + len <= end && path.is_empty()),
    )
}

/// The values of the functions `names` in the dynamic symbols of `elf` (a
/// 64-bit little-endian shared object), in order.
fn symbols(elf: &[u8], names: &[&str]) -> Option<Vec<usize>> {
    let u16_at =
        |at: usize| Some(u16::from_le_bytes(elf.get(at..at + 2)?.try_into().ok()?) as usize);
    let u32_at =
        |at: usize| Some(u32::from_le_bytes(elf.get(at..at + 4)?.try_into().ok()?) as usize);
    let u64_at =
        |at: usize| Some(u64::from_le_bytes(elf.get(at..at + 8)?.try_into().ok()?) as usize);
    if elf.get(..6)? != b"\x7fELF\x02\x01" {
        return None;
    }
    let (sections, each, count) = (u64_at(0x28)?, u16_at(0x3a)?, u16_at(0x3c)?);
    const DYNSYM: usize = 11;
    let table = (0..count)
        .map(|i| sections + i * each)
        .find(|&s| u32_at(s + 4) == Some(DYNSYM))?;
    let (at, bytes, link, entry) = (
        u64_at(table + 0x18)?,
        u64_at(table + 0x20)?,
        u32_at(table + 0x28)?,
        u64_at(table + 0x38)?,
    );
    let strings = u64_at(sections + link * each + 0x18)?;
    let mut found = vec![0usize; names.len()];
    for symbol in (at..at + bytes).step_by(entry.max(24)) {
        let (name, info, section, value) = (
            u32_at(symbol)?,
            *elf.get(symbol + 4)?,
            u16_at(symbol + 6)?,
            u64_at(symbol + 8)?,
        );
        // A function defined here, global or weak.
        if section == 0 || info & 0xf != 2 || !matches!(info >> 4, 1 | 2) {
            continue;
        }
        let text = elf.get(strings + name..)?;
        let text = &text[..text.iter().position(|&b| b == 0)?];
        if let Some(i) = names.iter().position(|n| n.as_bytes() == text)
            && found[i] == 0
        {
            found[i] = value;
        }
    }
    found.iter().all(|&v| v != 0).then_some(found)
}

/// The C library's `mmap` and `close` in this process, and Wine's way to a
/// handle's file descriptor.
fn find() -> Result<Direct, &'static str> {
    // SAFETY: plain lookups in ntdll, always loaded.
    let handle_to_fd = unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        GetProcAddress(ntdll, c"wine_server_handle_to_fd".as_ptr().cast())
    }
    .ok_or("ntdll has no wine_server_handle_to_fd")?;
    let maps = own_maps()?;
    let of_libc = |path: &str| {
        path.rsplit('/')
            .next()
            .is_some_and(|name| name == "libc.so.6")
    };
    let all: Vec<_> = maps
        .lines()
        .filter_map(mapping)
        .filter(|m| of_libc(m.4))
        .collect();
    let &(base, _, _, _, path) = all
        .iter()
        .find(|m| m.3 == 0)
        .ok_or("no libc.so.6 is mapped in this process")?;
    if all.iter().any(|m| m.4 != path) {
        return Err("more than one libc.so.6 is mapped in this process");
    }
    let file = host_file(path).map_err(|_| "the C library's file cannot be read")?;
    let values =
        symbols(&file, &["mmap", "close"]).ok_or("the C library's symbols were not found")?;
    let at = |value: usize| {
        let at = base + value;
        all.iter()
            .any(|m| m.2 && (m.0..m.1).contains(&at))
            .then_some(at)
    };
    let (mmap, close) = at(values[0])
        .zip(at(values[1]))
        .ok_or("the C library's functions are not where its file says")?;
    let syscall = symbols(&file, &["syscall"]).and_then(|v| at(v[0]));
    // SAFETY: the addresses of the C library's `mmap`, `close` and `syscall`, in its executable
    // mappings, called as the host's calling convention has them; and ntdll's export, of this
    // signature.
    unsafe {
        Ok(Direct {
            syscall: syscall.map(|at| std::mem::transmute::<usize, Syscall>(at)),
            mmap: std::mem::transmute::<usize, Mmap>(mmap),
            close: std::mem::transmute::<usize, Close>(close),
            handle_to_fd: std::mem::transmute::<unsafe extern "system" fn() -> isize, HandleToFd>(
                handle_to_fd,
            ),
        })
    }
}

/// A page of a section of our own shown this way, at the start: read and
/// written through it and through a view, made read-only, taken away.
fn probe(direct: &Direct) -> Result<(), &'static str> {
    const K64: usize = 64 << 10;
    // SAFETY: a section, a view and a reservation of our own, used as the title's are.
    unsafe {
        let section = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null(),
            PAGE_READWRITE | SEC_COMMIT,
            0,
            (2 * K64) as u32,
            std::ptr::null(),
        );
        if section.is_null() {
            return Err("the probe's section was not made");
        }
        let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 2 * K64).Value as *mut u8;
        let space = VirtualAlloc(std::ptr::null(), 2 * K64, MEM_RESERVE, PAGE_NOACCESS) as *mut u8;
        let fd = direct.fd_of(section);
        let result = (|| {
            if view.is_null() || space.is_null() {
                return Err("the probe's view or reservation was not made");
            }
            let fd = fd.ok_or("the section's file descriptor was not given")?;
            view.add(K64 + 5).write(0x5a);
            let at = space.add(K64);
            if !direct.show(at as usize, K64, fd, K64 as u64) {
                return Err("the probe's page was not shown");
            }
            if at.add(5).read() != 0x5a {
                return Err("the probe's page does not show the section's bytes");
            }
            at.add(6).write(0xa5);
            if view.add(K64 + 6).read() != 0xa5 {
                return Err("a write through the probe's page did not reach the section");
            }
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let mut old = 0;
            if VirtualQuery(at.cast(), &mut info, size_of_val(&info)) == 0
                || info.State != MEM_COMMIT
                || info.Protect != PAGE_READWRITE
                || info.RegionSize != K64
                || VirtualProtect(at.cast(), K64, PAGE_READONLY, &mut old) == 0
                || old != PAGE_READWRITE
                || VirtualProtect(at.cast(), K64, PAGE_READWRITE, &mut old) == 0
            {
                return Err(
                    "the probe's page is not committed read-write memory to the host, or its protection cannot be changed",
                );
            }
            if !hide(at as usize, K64)
                || VirtualQuery(at.cast(), &mut info, size_of_val(&info)) == 0
                || info.State != MEM_RESERVE
            {
                return Err("the probe's page was not taken away");
            }
            Ok(())
        })();
        if let Some(fd) = fd {
            (direct.close)(fd);
        }
        if !space.is_null() {
            VirtualFree(space.cast(), 0, MEM_RELEASE);
        }
        if !view.is_null() {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.cast() });
        }
        CloseHandle(section);
        result
    }
}

impl Direct {
    fn fd_of(&self, section: HANDLE) -> Option<i32> {
        let (mut fd, mut options) = (-1, 0);
        // SAFETY: Wine's own call; the descriptor it gives is ours to close.
        let status = unsafe { (self.handle_to_fd)(section, 0, &mut fd, &mut options) };
        (status >= 0 && fd >= 0).then_some(fd)
    }

    fn show(&self, base: usize, len: usize, fd: i32, offset: u64) -> bool {
        // SAFETY: over a range of a reservation of the title's that shows nothing (the caller
        // unmapped it): the file's pages first, then the host's books; nothing but the address
        // the title asked for is touched.
        unsafe {
            let at = (self.mmap)(
                base as *mut c_void,
                len,
                PROT_READ | PROT_WRITE,
                MAP_SHARED | MAP_FIXED,
                fd,
                offset as i64,
            );
            if at as usize != base {
                return false;
            }
            if VirtualAlloc(base as *const c_void, len, MEM_COMMIT, PAGE_READWRITE).is_null() {
                VirtualFree(base as *mut c_void, len, MEM_DECOMMIT);
                return false;
            }
        }
        true
    }
}

/// The host kernel asked directly which pages of write-watched memory were
/// written (`VICTORY_HOST_SCAN=0`: through Wine's `GetWriteWatch`, as before).
///
/// Wine keeps the write watch of `MEM_WRITE_WATCH` memory with the kernel's
/// own write protection (userfaultfd, resolved by the kernel) and answers
/// `GetWriteWatch` with one `PAGEMAP_SCAN` of `/proc/self/pagemap`, under its
/// one lock of the address space, which every fault, protection change and
/// query of the process waits for: 8 % of the submitting thread's samples
/// were in that call (2026-11-28; after dankxylese/leotux c3089c87 and
/// zocram4cc/victory-linux-perf, who measured its 99th percentile at
/// 124-175 us under load against 4-6 us for the scan alone). The same scan
/// is made here without the lock. It answers only where every mapping of the
/// range is write-watched by Wine (`PM_SCAN_CHECK_WPASYNC`: the kernel refuses
/// anything else, and Wine is then asked as before).
struct Scan {
    syscall: Syscall,
    /// `/proc/self/pagemap`.
    pagemap: i32,
}

static SCAN: std::sync::OnceLock<Scan> = std::sync::OnceLock::new();

const SYS_IOCTL: i64 = 16;
const SYS_OPENAT: i64 = 257;
const PAGEMAP_SCAN: i64 = 0xc060_6610;
const PAGE_IS_WPALLOWED: u64 = 1;
const PAGE_IS_WRITTEN: u64 = 2;
/// Protect what is told again; refuse mappings not write-protected so.
const PM_SCAN_WP_MATCHING: u64 = 1;
const PM_SCAN_CHECK_WPASYNC: u64 = 2;

impl Scan {
    /// One `PAGEMAP_SCAN` of `[at, end)`.
    fn ioctl(&self, flags: u64, at: u64, end: u64, regions: &mut [[u64; 3]], inverted: u64, mask: u64) -> (i64, u64) {
        // (struct pm_scan_arg: size, flags, start, end, walk_end, vec, vec_len, max_pages,
        // category_inverted, category_mask, category_anyof_mask, return_mask.)
        let mut arg: [u64; 12] =
            [96, flags, at, end, 0, regions.as_mut_ptr() as u64, regions.len() as u64, 0, inverted, mask, 0, PAGE_IS_WRITTEN];
        // SAFETY: the ioctl reads the structure and writes it and at most the regions given.
        let n = unsafe { (self.syscall)(SYS_IOCTL, self.pagemap.into(), PAGEMAP_SCAN, arg.as_mut_ptr() as i64, 0, 0, 0) };
        (n, arg[4])
    }

    /// The 4 KiB pages of `[start, start + len)` written since they were
    /// last asked about, added to `pages` in order and protected again.
    /// False, with nothing taken, if not all of it is write-watched memory.
    ///
    /// Two walks: the kernel refuses a range at its first mapping that is
    /// not write-watched, after it has taken the written pages of those
    /// before it, which would be lost. So the first walk takes nothing and
    /// matches nothing (pages allowed and not allowed at once), and only
    /// says whether every mapping is watched; the second takes.
    fn written(&self, start: usize, len: usize, pages: &mut Vec<usize>) -> bool {
        const REGIONS: usize = 512;
        let mut regions = [[0u64; 3]; REGIONS];
        let (mut at, end) = (start as u64, (start + len) as u64);
        if self.ioctl(PM_SCAN_CHECK_WPASYNC, at, end, &mut regions[..1], PAGE_IS_WPALLOWED, PAGE_IS_WPALLOWED).0 != 0 {
            return false;
        }
        while at < end {
            // (A mapping changed between the walks is refused here; what
            // was told before it in this call stays told.)
            let (n, walked) =
                self.ioctl(PM_SCAN_WP_MATCHING | PM_SCAN_CHECK_WPASYNC, at, end, &mut regions, 0, PAGE_IS_WPALLOWED | PAGE_IS_WRITTEN);
            if n < 0 {
                return at != start as u64;
            }
            for region in &regions[..(n as usize).min(REGIONS)] {
                pages.extend((region[0]..region[1]).step_by(4096).map(|page| page as usize));
            }
            if walked <= at || (n as usize) < REGIONS {
                break;
            }
            at = walked;
        }
        true
    }
}

/// Opens the host's page map and tells the GPU side how to ask, if the
/// kernel answers for write-watched memory of Wine's as it should.
fn scan_start(direct: &Direct) {
    // Read here: `VICTORY_HOST_SCAN=0` asks through Wine.
    if std::env::var_os("VICTORY_HOST_SCAN").is_some_and(|v| v == "0") {
        return;
    }
    let Some(syscall) = direct.syscall else {
        return;
    };
    // SAFETY: a call of the host kernel with arguments of our own; the descriptor is kept.
    // (AT_FDCWD, O_RDONLY | O_CLOEXEC.)
    let pagemap = unsafe { syscall(SYS_OPENAT, -100, c"/proc/self/pagemap".as_ptr() as i64, 0x80000, 0, 0, 0) };
    if pagemap < 0 {
        return;
    }
    let scan = Scan { syscall, pagemap: pagemap as i32 };
    match scan_probe(&scan) {
        Ok(()) => {
            if SCAN.set(scan).is_ok() {
                victory_gpu::title_host_scan(scan_written);
                tracing::info!(
                    "written pages of write-watched memory are asked of the host kernel directly \
                     (PAGEMAP_SCAN beside Wine's lock; VICTORY_HOST_SCAN=0: through GetWriteWatch)"
                );
            }
        }
        Err(why) => {
            // SAFETY: ours, from above.
            unsafe { (direct.close)(scan.pagemap) };
            tracing::info!(why, "written pages are asked through Wine's GetWriteWatch: the host kernel's scan does not answer as it does");
        }
    }
}

/// Write-watched memory of our own asked both ways: the scan tells what
/// `GetWriteWatch` would, takes what it tells, and refuses memory that is
/// not write-watched.
fn scan_probe(scan: &Scan) -> Result<(), &'static str> {
    use windows_sys::Win32::System::Memory::GetWriteWatch;
    const MEM_WRITE_WATCH: u32 = 0x20_0000;
    const LEN: usize = 16 * 4096;
    // SAFETY: two allocations of our own, freed before returning; the answer buffer holds 16.
    unsafe {
        let watched = VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE) as *mut u8;
        let plain = VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as *mut u8;
        let result = (|| {
            if watched.is_null() || plain.is_null() {
                return Err("the scan probe's memory was not made");
            }
            let wine = |reset: u32| {
                let mut found = [0usize; 16];
                let (mut count, mut granularity) = (found.len(), 0u32);
                (GetWriteWatch(reset, watched.cast(), LEN, found.as_mut_ptr().cast(), &mut count, &mut granularity) == 0)
                    .then(|| found[..count].to_vec())
            };
            let asked = |at: *mut u8| {
                let mut pages = Vec::new();
                scan.written(at as usize, LEN, &mut pages).then_some(pages)
            };
            // Whatever it holds now is taken by Wine's own asking.
            if wine(1).is_none() {
                return Err("Wine keeps no write watch");
            }
            watched.add(3 * 4096).write_volatile(1);
            watched.add(9 * 4096).write_volatile(1);
            let both = vec![watched as usize + 3 * 4096, watched as usize + 9 * 4096];
            if wine(0) != Some(both.clone()) {
                return Err("Wine's write watch did not tell two writes");
            }
            if asked(watched) != Some(both) {
                return Err("the scan did not tell what Wine's write watch tells");
            }
            if wine(0) != Some(Vec::new()) || asked(watched) != Some(Vec::new()) {
                return Err("the scan did not take what it told");
            }
            watched.add(5 * 4096).write_volatile(1);
            if wine(1) != Some(vec![watched as usize + 5 * 4096]) {
                return Err("a write after the scan was not told by Wine's write watch");
            }
            plain.write_volatile(1);
            if asked(plain).is_some() {
                return Err("the scan answered for memory that is not write-watched");
            }
            Ok(())
        })();
        for at in [watched, plain] {
            if !at.is_null() {
                VirtualFree(at.cast(), 0, MEM_RELEASE);
            }
        }
        result
    }
}

/// What the GPU side asks with (`victory_gpu::title_host_scan`).
fn scan_written(start: usize, len: usize, pages: &mut Vec<usize>) -> bool {
    SCAN.get().is_some_and(|scan| scan.written(start, len, pages))
}

/// Makes `[base, base + len)`, a stretch of a reservation of [`Spaces`] that
/// shows nothing, committed memory of the process's own in one mapping of the
/// host's: one `mmap` of fresh memory over all of it, then the host's books.
/// (Committed piece by piece, with pages written in between, the host kernel
/// keeps a mapping for each piece: memory of the process's own all the same,
/// but not what its graphics driver takes by address, `xmem`'s `show_home`.)
pub(crate) fn own(base: usize, len: usize) -> bool {
    let Some(direct) = DIRECT.as_ref() else {
        return false;
    };
    // SAFETY: over a range of a reservation of the title's that shows nothing
    // (the caller looked): fresh memory first, then the host's books; nothing
    // but that range is touched.
    unsafe {
        let at = (direct.mmap)(
            base as *mut c_void,
            len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED | MAP_NORESERVE,
            -1,
            0,
        );
        if at as usize != base {
            return false;
        }
        if VirtualAlloc(base as *const c_void, len, MEM_COMMIT, PAGE_READWRITE).is_null() {
            VirtualFree(base as *mut c_void, len, MEM_DECOMMIT);
            return false;
        }
    }
    true
}

/// The file descriptor behind `section`, to show its pages with; `None` if
/// pages are shown as views ([`on`]) or the host gives none.
pub(crate) fn fd_of(section: HANDLE) -> Option<i32> {
    DIRECT.as_ref()?.fd_of(section)
}

/// Closes a descriptor [`fd_of`] gave.
pub(crate) fn close(fd: i32) {
    if let Some(direct) = DIRECT.as_ref() {
        // SAFETY: a descriptor of ours, used by no mapping call any more (those that were made
        // with it keep the file on their own).
        unsafe { (direct.close)(fd) };
    }
}

/// Shows `len` bytes of the file `fd` from `offset` on at `base`, read-write,
/// in a reservation of [`Spaces`] that shows nothing there.
pub(crate) fn show(base: usize, len: usize, fd: i32, offset: u64) -> bool {
    DIRECT
        .as_ref()
        .is_some_and(|direct| direct.show(base, len, fd, offset))
}

/// Takes away what [`show`] put at `[base, base + len)`: reserved, as before.
pub(crate) fn hide(base: usize, len: usize) -> bool {
    // SAFETY: a range of a reservation of the title's; under Wine a decommit maps fresh
    // inaccessible memory over it, whatever was there.
    unsafe { VirtualFree(base as *mut c_void, len, MEM_DECOMMIT) != 0 }
}

/// The reservations that stand for placeholders, in the pieces the title cut
/// them into (it splits, joins and releases placeholders as the host has
/// them): start and bytes.
#[derive(Default)]
pub(crate) struct Spaces(BTreeMap<usize, usize>);

static SPACES: LazyLock<Mutex<Spaces>> = LazyLock::new(Default::default);
/// Whether there is any, for those who ask at every call.
static ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn spaces() -> std::sync::MutexGuard<'static, Spaces> {
    SPACES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `at` lies in a reservation that stands for a placeholder.
pub(crate) fn holds(at: usize) -> bool {
    ANY.load(std::sync::atomic::Ordering::Relaxed) && spaces().piece(at).is_some()
}

impl Spaces {
    /// A reservation made in a placeholder's stead.
    pub(crate) fn made(&mut self, at: usize, len: usize) {
        self.0.insert(at, len);
        ANY.store(true, std::sync::atomic::Ordering::Relaxed);
        victory_gpu::title_view_space(at, len, true);
    }

    /// The piece that holds `at`: its start and bytes.
    pub(crate) fn piece(&self, at: usize) -> Option<(usize, usize)> {
        self.0
            .range(..=at)
            .next_back()
            .map(|(&start, &len)| (start, len))
            .filter(|&(start, len)| at < start + len)
    }

    /// `[at, at + len)` becomes a piece of its own, if it lies in one.
    pub(crate) fn split(&mut self, at: usize, len: usize) -> bool {
        let Some((start, bytes)) = self
            .piece(at)
            .filter(|&(start, bytes)| len != 0 && at + len <= start + bytes)
        else {
            return false;
        };
        if start < at {
            self.0.insert(start, at - start);
        }
        self.0.insert(at, len);
        if at + len < start + bytes {
            self.0.insert(at + len, start + bytes - at - len);
        }
        true
    }

    /// The pieces that make up `[at, at + len)` exactly become one.
    pub(crate) fn join(&mut self, at: usize, len: usize) -> bool {
        let inside: Vec<(usize, usize)> = self
            .0
            .range(at..at + len)
            .map(|(&start, &bytes)| (start, bytes))
            .collect();
        let whole = inside.first().is_some_and(|p| p.0 == at)
            && inside.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0)
            && inside.last().is_some_and(|p| p.0 + p.1 == at + len);
        if whole {
            for (start, _) in inside {
                self.0.remove(&start);
            }
            self.0.insert(at, len);
        }
        whole
    }

    /// The piece that starts at `at` is the title's no more: its bytes.
    pub(crate) fn released(&mut self, at: usize) -> Option<usize> {
        let len = self.0.remove(&at)?;
        victory_gpu::title_view_space(at, len, false);
        Some(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mapping_line_is_read() {
        let line = "7f08d7a00000-7f08d7b70000 r-xp 00024000 103:02 1234567                    /usr/lib/libc.so.6";
        assert_eq!(
            mapping(line),
            Some((
                0x7f08_d7a0_0000,
                0x7f08_d7b7_0000,
                true,
                0x24000,
                "/usr/lib/libc.so.6"
            ))
        );
        assert_eq!(
            mapping("7f08d7a00000-7f08d7b70000 rw-p 00000000 00:00 0"),
            None
        );
    }

    #[test]
    fn pieces_are_cut_joined_and_released() {
        let mut spaces = Spaces::default();
        spaces.0.insert(0x10_0000, 0x10_0000);
        assert!(spaces.split(0x14_0000, 0x2_0000));
        assert_eq!(spaces.piece(0x13_ffff), Some((0x10_0000, 0x4_0000)));
        assert_eq!(spaces.piece(0x15_0000), Some((0x14_0000, 0x2_0000)));
        assert_eq!(spaces.piece(0x1f_ffff), Some((0x16_0000, 0xa_0000)));
        assert_eq!(spaces.piece(0x20_0000), None);
        // Not across pieces, and not what is no piece.
        assert!(!spaces.split(0x13_0000, 0x2_0000));
        assert!(!spaces.join(0x10_0000, 0x5_0000));
        assert!(spaces.join(0x10_0000, 0x6_0000));
        assert_eq!(spaces.piece(0x15_0000), Some((0x10_0000, 0x6_0000)));
    }

    #[test]
    fn functions_are_found_in_dynamic_symbols() {
        // Two sections: the dynamic symbols (two of them) and their strings.
        let mut elf = vec![0u8; 0x40];
        elf[..6].copy_from_slice(b"\x7fELF\x02\x01");
        let strings = b"\0mmap\0close\0";
        let (symbols_at, strings_at) = (0x40usize, 0x40 + 3 * 24);
        let sections_at = strings_at + strings.len();
        let mut symbol = |name: u32, info: u8, section: u16, value: u64| {
            elf.extend(name.to_le_bytes());
            elf.extend([info, 0]);
            elf.extend(section.to_le_bytes());
            elf.extend(value.to_le_bytes());
            elf.extend(0u64.to_le_bytes());
        };
        symbol(0, 0, 0, 0);
        symbol(6, 0x12, 1, 0x2000);
        symbol(1, 0x22, 1, 0x1000);
        elf.extend(strings);
        let mut section = |kind: u32, at: usize, bytes: usize, link: u32, entry: u64| {
            let mut s = [0u8; 0x40];
            s[4..8].copy_from_slice(&kind.to_le_bytes());
            s[0x18..0x20].copy_from_slice(&(at as u64).to_le_bytes());
            s[0x20..0x28].copy_from_slice(&(bytes as u64).to_le_bytes());
            s[0x28..0x2c].copy_from_slice(&link.to_le_bytes());
            s[0x38..0x40].copy_from_slice(&entry.to_le_bytes());
            elf.extend(s);
        };
        section(11, symbols_at, 3 * 24, 1, 24);
        section(3, strings_at, strings.len(), 0, 0);
        elf[0x28..0x30].copy_from_slice(&(sections_at as u64).to_le_bytes());
        elf[0x3a..0x3c].copy_from_slice(&0x40u16.to_le_bytes());
        elf[0x3c..0x3e].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(
            super::symbols(&elf, &["mmap", "close"]),
            Some(vec![0x1000, 0x2000])
        );
        assert_eq!(super::symbols(&elf, &["mmap", "munmap"]), None);
    }
}
