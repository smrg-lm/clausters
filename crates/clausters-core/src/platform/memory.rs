//! **Whether there is memory for something before it is made.** An allocation
//! that fails ends the program, and a page's module ends at the size it was
//! built to reach, so what is as large as somebody asks (a buffer, a file read
//! whole, a take analyzed) asks here first and is refused with its reason,
//! with what is open left as it was.

/// The bytes the machine can give without swapping, where it says so: Linux
/// grants a reservation past them and ends the process when it is written.
#[must_use]
pub fn available() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let said = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = said.lines().find(|l| l.starts_with("MemAvailable:"))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb << 10)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// **An empty vector with room for `len` items**, or why there is none.
///
/// # Errors
/// When the machine, or the module, has no memory for them.
pub fn vec_for<T>(len: usize) -> Result<Vec<T>, String> {
    let bytes = (len as u64).saturating_mul(size_of::<T>() as u64);
    let mut made: Vec<T> = Vec::new();
    if available().is_some_and(|free| bytes > free) || made.try_reserve_exact(len).is_err() {
        return Err(refused(bytes));
    }
    Ok(made)
}

/// **Whether `bytes` more would fit**, for work whose own allocations do not
/// ask: they are taken and given back.
///
/// # Errors
/// When they would not.
pub fn room_for(bytes: u64) -> Result<(), String> {
    let len = usize::try_from(bytes).map_err(|_| refused(bytes))?;
    // kept from the compiler, which may drop a reservation nobody reads
    std::hint::black_box(vec_for::<u8>(len)?);
    Ok(())
}

fn refused(bytes: u64) -> String {
    format!("no memory for {} MB", bytes.div_ceil(1 << 20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_is_refused_and_what_does_is_made() {
        assert!(vec_for::<f32>(1000).unwrap().capacity() >= 1000);
        assert!(room_for(1 << 20).is_ok());
        assert!(vec_for::<f32>(usize::MAX / 2).is_err());
        let why = room_for(1 << 62).unwrap_err();
        assert!(why.starts_with("no memory for "), "{why}");
    }
}
