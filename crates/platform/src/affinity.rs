//! Windows scheduling information for sizing the desktop playback pools.

use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};

/// Logical CPUs available to this process and its Windows processor group.
/// Windows can return empty masks for a multi-group process. Keep the system
/// default in that case instead of treating an unknown limit as a single CPU.
pub fn process_cpu_counts() -> Option<(usize, usize)> {
    let (mut process, mut system) = (0usize, 0usize);
    // SAFETY: GetCurrentProcess returns a pseudo-handle valid for this process
    // that must not be closed. Both output pointers refer to distinct live
    // usize values matching the Windows DWORD_PTR type throughout the call.
    unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) }.ok()?;
    let allowed = (process & system).count_ones() as usize;
    (allowed != 0).then_some((allowed, system.count_ones() as usize))
}
