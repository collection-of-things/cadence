/// This computer's name, as the OS reports it.
#[cfg(unix)]
pub fn host_name() -> Option<String> {
    let mut bytes = [0 as libc::c_char; 256];
    // SAFETY: the pointer and length describe `bytes`, which outlives the call.
    if unsafe { libc::gethostname(bytes.as_mut_ptr(), bytes.len()) } != 0 {
        return None;
    }
    let name: Vec<u8> = bytes.iter().take_while(|byte| **byte != 0).map(|byte| *byte as u8).collect();
    Some(String::from_utf8_lossy(&name).into_owned())
}

/// This computer's name, as the OS reports it.
#[cfg(not(unix))]
pub fn host_name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}
