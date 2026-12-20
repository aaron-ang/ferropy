use windows_sys::Win32::System::Threading;

pub(super) fn exhausted() -> bool {
    let mut low = 0;
    let mut high = 0;
    let mut guarantee = 0;
    // SAFETY: each pointer names a live output of the required size. A zero
    // guarantee queries the current thread's reserve without changing it.
    unsafe {
        Threading::GetCurrentThreadStackLimits(&raw mut low, &raw mut high);
        Threading::SetThreadStackGuarantee(&raw mut guarantee);
    }
    // CPython 3.14's hardware_stack_limits and tstate_set_stack reserve two
    // _PyOS_STACK_MARGIN_BYTES above the OS guarantee. Older 64-bit Windows
    // builds only count C calls, which does not bound Rust's stack frames.
    let margin = if cfg!(py_sys_config = "Py_DEBUG") {
        4096
    } else {
        2048
    } * size_of::<usize>();
    let current = (&raw const low).addr();
    current < low + guarantee as usize + 2 * margin
}
