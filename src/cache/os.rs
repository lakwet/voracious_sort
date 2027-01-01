//! Cache and page sizes and the number of cores asked to the system (Windows,
//! Linux, macOS); `None` elsewhere or when the query fails.

#[cfg(all(windows, not(miri)))]
mod imp {
    // Layouts from the Windows SDK (winnt.h, sysinfoapi.h).
    const RELATION_PROCESSOR_CORE: u32 = 0;
    const RELATION_CACHE: u32 = 2;
    const CACHE_UNIFIED: u32 = 0;
    const CACHE_DATA: u32 = 2;

    #[repr(C)]
    struct SystemInfo {
        oem_id: u32,
        page_size: u32,
        minimum_application_address: *mut u8,
        maximum_application_address: *mut u8,
        active_processor_mask: usize,
        number_of_processors: u32,
        processor_type: u32,
        allocation_granularity: u32,
        processor_level: u16,
        processor_revision: u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalProcessorInformationEx(
            relationship: u32,
            buffer: *mut u8,
            returned_length: *mut u32,
        ) -> i32;
        fn GetSystemInfo(info: *mut SystemInfo);
    }

    /// The L2 of the fastest cores (data or unified) and the page size, in
    /// bytes.
    pub(crate) fn query() -> (Option<usize>, Option<usize>) { (fastest(2), page()) }

    /// The L1 data, L2 and L3 of the fastest cores, in bytes.
    pub(crate) fn levels() -> [Option<usize>; 3] { [fastest(1), fastest(2), fastest(3)] }

    /// The line size of the L1 data caches, in bytes (the largest reported:
    /// CACHE_RELATIONSHIP's LineSize, see `fastest`).
    pub(crate) fn line() -> Option<usize> {
        let b = entries(RELATION_CACHE)?;
        let mut line: Option<usize> = None;
        let mut off = 0;
        while off + 20 <= b.len() {
            let (rel, size) = (u32_at(&b, off)?, u32_at(&b, off + 4)? as usize);
            if size == 0 {
                break;
            }
            if rel == RELATION_CACHE && b[off + 8] == 1 && u32_at(&b, off + 16)? == CACHE_DATA {
                let l = u16_at(&b, off + 10)? as usize;
                line = Some(line.map_or(l, |s| s.max(l)));
            }
            off += size;
        }
        line
    }

    fn page() -> Option<usize> {
        let mut info = std::mem::MaybeUninit::<SystemInfo>::zeroed();
        // SAFETY: GetSystemInfo fills the whole structure, whose layout
        // matches SYSTEM_INFO; it cannot fail.
        let info = unsafe {
            GetSystemInfo(info.as_mut_ptr());
            info.assume_init()
        };
        Some(info.page_size as usize)
    }

    /// The entries of one relationship, as returned by
    /// GetLogicalProcessorInformationEx.
    fn entries(relationship: u32) -> Option<Vec<u8>> {
        let mut len: u32 = 0;
        // SAFETY: a null buffer with length 0 only asks for the needed size.
        unsafe { GetLogicalProcessorInformationEx(relationship, std::ptr::null_mut(), &mut len) };
        if len == 0 {
            return None;
        }
        // u64 storage: entries are 8-byte aligned.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: the buffer holds at least `len` bytes.
        let ok = unsafe {
            GetLogicalProcessorInformationEx(relationship, buf.as_mut_ptr() as *mut u8, &mut len)
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: `len <= 8 * buf.len()` bytes were written by the call.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, len as usize) };
        Some(bytes.to_vec())
    }

    fn u16_at(b: &[u8], o: usize) -> Option<u16> {
        b.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]))
    }
    fn u32_at(b: &[u8], o: usize) -> Option<u32> {
        b.get(o..o + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
    }
    fn u64_at(b: &[u8], o: usize) -> Option<u64> {
        b.get(o..o + 8)
            .map(|x| u64::from_le_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]))
    }

    /// A GROUP_AFFINITY at `o`: its mask (a KAFFINITY, pointer-sized: 4 bytes
    /// on 32-bit Windows, the group after it) and its group.
    pub(crate) fn group_mask_at(b: &[u8], o: usize) -> Option<(u64, u16)> {
        if cfg!(target_pointer_width = "64") {
            Some((u64_at(b, o)?, u16_at(b, o + 8)?))
        } else {
            Some((u32_at(b, o)? as u64, u16_at(b, o + 4)?))
        }
    }

    /// The physical cores.
    pub(crate) fn cores() -> Option<usize> { Some(core_masks().len()) }

    /// The logical processors of the cores of the highest efficiency class
    /// (the performance cores of a hybrid CPU; every core when they are all
    /// alike), as (group, mask) pairs.
    fn fastest_cores() -> Vec<(u16, u64)> {
        let cores = core_masks();
        let top = cores.iter().map(|c| c.0).max();
        cores.into_iter().filter(|c| Some(c.0) == top).map(|c| (c.1, c.2)).collect()
    }

    /// The efficiency class, group and mask of logical processors of each core.
    /// Entries: Relationship u32, Size u32, then PROCESSOR_RELATIONSHIP: Flags
    /// u8, EfficiencyClass u8, Reserved [20], GroupCount u16, GroupMask (Mask
    /// u64, Group u16, Reserved u16[3]).
    fn core_masks() -> Vec<(u8, u16, u64)> {
        let Some(b) = entries(RELATION_PROCESSOR_CORE) else { return Vec::new() };
        let mut cores: Vec<(u8, u16, u64)> = Vec::new();
        let mut off = 0;
        while off + 48 <= b.len() {
            let (Some(rel), Some(size)) = (u32_at(&b, off), u32_at(&b, off + 4)) else { break };
            if size == 0 {
                break;
            }
            if rel == RELATION_PROCESSOR_CORE {
                if let Some((mask, group)) = group_mask_at(&b, off + 32) {
                    cores.push((b[off + 9], group, mask));
                }
            }
            off += size as usize;
        }
        cores
    }

    /// The physical cores that share the cache of `wanted` level (2 or 3) of the fastest
    /// cores (`fastest`: the smallest such cache): those whose logical processors are in
    /// its mask. Entries: as `fastest`.
    pub(crate) fn sharing(wanted: u8) -> Option<usize> {
        let b = entries(RELATION_CACHE)?;
        let (fast, cores) = (fastest_cores(), core_masks());
        let mut best: Option<(usize, usize)> = None;
        let mut off = 0;
        while off + 20 <= b.len() {
            let (rel, size) = (u32_at(&b, off)?, u32_at(&b, off + 4)? as usize);
            if size == 0 {
                break;
            }
            let (level, kind) = (b[off + 8], u32_at(&b, off + 16)?);
            let data = kind == CACHE_DATA || kind == CACHE_UNIFIED;
            if rel == RELATION_CACHE && level == wanted && data {
                if let Some((mask, group)) = group_mask_at(&b, off + 40) {
                    let bytes = u32_at(&b, off + 12)? as usize;
                    let within = |g: u16, m: u64| g == group && m & mask != 0;
                    let shared = cores.iter().filter(|c| within(c.1, c.2)).count();
                    let serves_fast = fast.iter().any(|&(g, m)| within(g, m));
                    if serves_fast && best.is_none_or(|(least, _)| bytes < least) {
                        best = Some((bytes, shared));
                    }
                }
            }
            off += size;
        }
        best.map(|(_, shared)| shared)
    }

    /// The data or unified cache of `wanted` level that serves the fastest
    /// cores (the smallest such, in bytes); without core classes, the
    /// smallest of that level. Hybrid CPUs report a cache per core type: the
    /// smallest is the efficiency cores' (Core Ultra 185H: L1 data 32 KiB of
    /// the E cores, the P cores have 48 KiB; Ryzen AI 9 HX 370: L3 8 MiB of the
    /// Zen 5c cores, the Zen 5 cores have 16 MiB), and a sort runs on a fast
    /// core. Entries: Relationship u32, Size u32, then CACHE_RELATIONSHIP:
    /// Level u8, Associativity u8, LineSize u16, CacheSize u32, Type u32,
    /// Reserved [18], GroupCount u16, GroupMask (Mask u64, Group u16, ...).
    fn fastest(wanted: u8) -> Option<usize> {
        let b = entries(RELATION_CACHE)?;
        let fast = fastest_cores();
        let mut any: Option<usize> = None;
        let mut of_fast: Option<usize> = None;
        let mut off = 0;
        while off + 20 <= b.len() {
            let (rel, size) = (u32_at(&b, off)?, u32_at(&b, off + 4)? as usize);
            if size == 0 {
                break;
            }
            if rel == RELATION_CACHE {
                let level = b[off + 8];
                let cache_size = u32_at(&b, off + 12)? as usize;
                let kind = u32_at(&b, off + 16)?;
                if level == wanted && (kind == CACHE_DATA || kind == CACHE_UNIFIED) {
                    any = Some(any.map_or(cache_size, |s| s.min(cache_size)));
                    let serves_fast = match group_mask_at(&b, off + 40) {
                        Some((mask, group)) => {
                            fast.iter().any(|&(g, m)| g == group && m & mask != 0)
                        },
                        None => false,
                    };
                    if serves_fast {
                        of_fast = Some(of_fast.map_or(cache_size, |s| s.min(cache_size)));
                    }
                }
            }
            off += size;
        }
        of_fast.or(any)
    }
}

#[cfg(all(target_os = "linux", not(miri)))]
mod imp {
    extern "C" {
        // `long sysconf(int)`: `c_long` is 32 bits on 32-bit Linux.
        fn sysconf(name: std::ffi::c_int) -> std::ffi::c_long;
    }
    /// `_SC_PAGESIZE` (glibc and musl).
    const SC_PAGESIZE: std::ffi::c_int = 30;

    /// The smallest L2 (data or unified) and the page size, in bytes.
    pub(crate) fn query() -> (Option<usize>, Option<usize>) {
        // SAFETY: sysconf has no preconditions.
        let page = unsafe { sysconf(SC_PAGESIZE) };
        (smallest(2), if page > 0 { Some(page as usize) } else { None })
    }

    /// The smallest L1, L2 and L3 (data or unified), in bytes.
    pub(crate) fn levels() -> [Option<usize>; 3] { [smallest(1), smallest(2), smallest(3)] }

    /// The line size of the first CPU's first cache, in bytes.
    pub(crate) fn line() -> Option<usize> {
        let path = "/sys/devices/system/cpu/cpu0/cache/index0/coherency_line_size";
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    /// Sizes like "1024K" or "12M".
    pub(crate) fn parse_size(s: &str) -> Option<usize> {
        let s = s.trim();
        let (num, mult) = match s.chars().last()? {
            'K' => (&s[..s.len() - 1], 1 << 10),
            'M' => (&s[..s.len() - 1], 1 << 20),
            'G' => (&s[..s.len() - 1], 1 << 30),
            _ => (s, 1),
        };
        // Checked: an absurd size reads as unknown instead of overflowing.
        num.parse::<usize>().ok().and_then(|v| v.checked_mul(mult))
    }

    /// The physical cores: the logical CPUs that share one list the same.
    pub(crate) fn cores() -> Option<usize> {
        let siblings = |cpu: std::path::PathBuf| {
            std::fs::read_to_string(cpu.join("topology/thread_siblings_list")).ok()
        };
        Some(distinct(cpus()?.filter_map(siblings)))
    }

    /// The physical cores that share the first CPU's cache of `wanted` level (2 or 3; data
    /// or unified): the CPUs of its `shared_cpu_list`, those of a core counted once.
    pub(crate) fn sharing(wanted: u8) -> Option<usize> {
        let cpus = std::path::Path::new("/sys/devices/system/cpu");
        let read = |f: std::path::PathBuf| std::fs::read_to_string(f).ok();
        for index in std::fs::read_dir(cpus.join("cpu0/cache")).ok()?.flatten() {
            let of = |f: &str| read(index.path().join(f));
            let (Some(level), Some(kind)) = (of("level"), of("type")) else { continue };
            let level = level.trim().parse::<u8>().ok() == Some(wanted);
            if level && matches!(kind.trim(), "Data" | "Unified") {
                let siblings =
                    |cpu| read(cpus.join(format!("cpu{cpu}/topology/thread_siblings_list")));
                let cores =
                    distinct(list(&of("shared_cpu_list")?)?.into_iter().filter_map(siblings));
                return (cores > 0).then_some(cores);
            }
        }
        None
    }

    /// The CPUs of a list like "0-3,8,10-11".
    pub(crate) fn list(list: &str) -> Option<Vec<usize>> {
        let mut all = Vec::new();
        for part in list.trim().split(',') {
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            let (a, b) = (a.trim().parse::<usize>().ok()?, b.trim().parse::<usize>().ok()?);
            if b < a {
                return None;
            }
            all.extend(a..=b);
        }
        Some(all)
    }

    /// The number of different lists.
    pub(crate) fn distinct(lists: impl Iterator<Item = String>) -> usize {
        lists.collect::<std::collections::HashSet<_>>().len()
    }

    /// The folder of each logical CPU.
    fn cpus() -> Option<impl Iterator<Item = std::path::PathBuf>> {
        let all = std::fs::read_dir("/sys/devices/system/cpu").ok()?;
        Some(all.flatten().filter(|f| is_cpu(&f.file_name().to_string_lossy())).map(|f| f.path()))
    }

    /// Whether a folder's name is a CPU's: "cpu" and its number.
    pub(crate) fn is_cpu(name: &str) -> bool {
        name.strip_prefix("cpu")
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    }

    /// Smallest data or unified cache of `wanted` level over the CPUs.
    fn smallest(wanted: u32) -> Option<usize> {
        let mut smallest: Option<usize> = None;
        for cpu in cpus()? {
            let Ok(indexes) = std::fs::read_dir(cpu.join("cache")) else { continue };
            for index in indexes.flatten() {
                let read = |f: &str| std::fs::read_to_string(index.path().join(f)).ok();
                let (Some(level), Some(kind), Some(size)) =
                    (read("level"), read("type"), read("size"))
                else {
                    continue;
                };
                if level.trim().parse::<u32>().ok() == Some(wanted)
                    && matches!(kind.trim(), "Data" | "Unified")
                {
                    if let Some(v) = parse_size(&size) {
                        smallest = Some(smallest.map_or(v, |s| s.min(v)));
                    }
                }
            }
        }
        smallest
    }
}

#[cfg(all(target_os = "macos", not(miri)))]
mod imp {
    extern "C" {
        fn sysctlbyname(
            name: *const u8,
            oldp: *mut u8,
            oldlenp: *mut usize,
            newp: *mut u8,
            newlen: usize,
        ) -> i32;
    }

    /// Integer sysctl value (`name` NUL-terminated).
    fn sysctl(name: &[u8]) -> Option<usize> {
        let mut v: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        // SAFETY: `name` is NUL-terminated, `v` holds `len` bytes; the call
        // writes at most `len` bytes and updates `len`.
        let r = unsafe {
            sysctlbyname(
                name.as_ptr(),
                &mut v as *mut u64 as *mut u8,
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if r != 0 || (len != 4 && len != 8) {
            return None;
        }
        Some(if len == 4 { v as u32 as usize } else { v as usize })
    }

    /// The L2 and the page size, in bytes. Apple Silicon reports one value
    /// per performance level: the performance cores' (`perflevel0`), where
    /// macOS runs a busy thread, so a sort's thresholds follow them; tuned
    /// for an idle machine, the whole L2 of their cluster (M2: 16 MiB, not
    /// the 4 MiB of the efficiency cores that the smallest value gave:
    /// u32 at 500k-1M lost 12-13 cells of 53 against the rivals with it, 3-4
    /// with 16 MiB). Intel Macs: the global value.
    pub(crate) fn query() -> (Option<usize>, Option<usize>) {
        let l2 = sysctl(b"hw.perflevel0.l2cachesize\0").or_else(|| sysctl(b"hw.l2cachesize\0"));
        (l2, sysctl(b"hw.pagesize\0"))
    }

    /// The L1 data, L2 and L3 sizes, in bytes (the performance cores' on
    /// Apple Silicon, as `query`: 128 KiB of L1 data, not the 64 KiB the
    /// global value gives).
    pub(crate) fn levels() -> [Option<usize>; 3] {
        let l1 = sysctl(b"hw.perflevel0.l1dcachesize\0").or_else(|| sysctl(b"hw.l1dcachesize\0"));
        [l1, query().0, sysctl(b"hw.l3cachesize\0")]
    }

    /// The physical cores.
    pub(crate) fn cores() -> Option<usize> { sysctl(b"hw.physicalcpu\0") }

    /// The physical cores of the fastest kind (`perflevel0`; none reported on Intel Macs).
    pub(crate) fn fast_cores() -> Option<usize> { sysctl(b"hw.perflevel0.physicalcpu\0") }

    /// The cores that share a cache of `wanted` level: the performance cores of a cluster for
    /// the L2 of Apple Silicon, every core for the L3 of an Intel Mac.
    pub(crate) fn sharing(wanted: u8) -> Option<usize> {
        match wanted {
            2 => sysctl(b"hw.perflevel0.cpusperl2\0"),
            _ => cores(),
        }
    }

    /// The cache line size, in bytes (Apple Silicon: 128).
    pub(crate) fn line() -> Option<usize> { sysctl(b"hw.cachelinesize\0") }
}

// Other systems, and Miri (no foreign calls): the default sizes.
#[cfg(any(miri, not(any(windows, target_os = "linux", target_os = "macos"))))]
mod imp {
    /// The smallest L2 (data or unified) and the page size, in bytes.
    pub(crate) fn query() -> (Option<usize>, Option<usize>) { (None, None) }

    /// The smallest L1, L2 and L3 (data or unified), in bytes.
    pub(crate) fn levels() -> [Option<usize>; 3] { [None, None, None] }

    /// The cache line size, in bytes.
    pub(crate) fn line() -> Option<usize> { None }

    /// The physical cores.
    pub(crate) fn cores() -> Option<usize> { None }

    /// Unknown.
    pub(crate) fn sharing(_: u8) -> Option<usize> { None }
}

#[cfg(all(target_os = "macos", not(miri)))] pub(super) use imp::fast_cores;
#[cfg(all(test, windows, not(miri)))] pub(super) use imp::group_mask_at;
pub(super) use imp::{cores, levels, line, query, sharing};
#[cfg(all(test, target_os = "linux", not(miri)))]
pub(super) use imp::{distinct, is_cpu, list, parse_size};
