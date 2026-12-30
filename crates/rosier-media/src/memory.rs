//! Settings of this process that keep freed memory from staying in use.

#![expect(unsafe_code, reason = "settings of the allocators and the system")]

/// Keeps memory that is not in use from staying resident.
///
/// The C libraries (Mesa, libmpv) allocate through glibc, which gives each
/// thread that allocates its own arena. With dozens of worker threads these
/// held about 220 MB for one open photo. Two arenas are enough.
///
/// glibc gives a large block back to the system when it is freed, but takes
/// larger and larger ones for small as they come and go. The frames of many
/// videos then left holes that stayed in use. With 300 of them in the library,
/// rosier took 2.2 GB in place of 2.6 GB, and the same time of the CPU. The parts
/// of a 1080p frame are half a megabyte and more. From 256 KB on they go back
/// too, which took off another 70 MB with 28 videos on screen.
///
/// mimalloc keeps freed pages committed for a while by default. Handing them
/// back at once costs no measurable time. One 12 MP photo opened went from
/// about 1,000 MB at its peak to 660 MB.
pub fn trim() {
    /// A block from this size on is the system's own, and goes back to it.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    const LARGE: libc::c_int = 256 << 10;
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only sets a tunable; called before any other thread starts.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 2 << 20);
    }
    // mi_option_purge_delay in the bundled mimalloc v2's mimalloc.h (right
    // after eager_commit_delay, 14); libmimalloc-sys does not name it.
    const PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;
    // SAFETY: mi_option_set only stores an option value.
    unsafe {
        libmimalloc_sys::mi_option_set(PURGE_DELAY, 0);
    }
    no_huge_pages();
}

/// The memory of this computer in bytes. 8 GB where the system does not say.
pub fn installed() -> u64 {
    const UNKNOWN: u64 = 8 << 30;
    #[cfg(unix)]
    {
        // SAFETY: sysconf takes a number and only returns one.
        let (pages, size) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
        match (u64::try_from(pages), u64::try_from(size)) {
            (Ok(pages), Ok(size)) if pages > 0 && size > 0 => pages.saturating_mul(size),
            _ => UNKNOWN,
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetPhysicallyInstalledSystemMemory(kilobytes: *mut u64) -> i32;
        }
        let mut kilobytes = 0;
        // SAFETY: it writes one number, to a place that is there.
        let ok = unsafe { GetPhysicallyInstalledSystemMemory(&raw mut kilobytes) };
        if ok != 0 && kilobytes > 0 { kilobytes.saturating_mul(1024) } else { UNKNOWN }
    }
    #[cfg(not(any(unix, windows)))]
    UNKNOWN
}

/// Turns off transparent huge pages for rosier and every program it starts from
/// now on (the video helpers, the desktop's menu refresh).
///
/// mimalloc asks for them on its memory, and freed memory then stayed in use.
/// After a scroll through 23,000 pictures, rosier and its video helper kept 563
/// MB with them and 432 MB without, and the grid paged as fast.
fn no_huge_pages() {
    #[cfg(target_os = "linux")]
    // SAFETY: PR_SET_THP_DISABLE only sets a flag on this process, which
    // the processes it starts inherit.
    unsafe {
        libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(target_os = "linux")]
    fn transparent_huge_pages_are_turned_off_for_rosier() {
        super::no_huge_pages();
        // SAFETY: PR_GET_THP_DISABLE only reads the process's setting.
        assert_eq!(unsafe { libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0) }, 1);
    }
}
