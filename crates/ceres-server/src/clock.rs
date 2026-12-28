//! The time on the wall where the server is.

pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

#[cfg(unix)]
pub fn now() -> Local {
    // SAFETY: both only write to the memory given
    let t = unsafe {
        let mut out: libc::tm = std::mem::zeroed();
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut out);
        out
    };
    Local { year: t.tm_year + 1900, month: t.tm_mon as u32 + 1, day: t.tm_mday as u32, hour: t.tm_hour as u32, minute: t.tm_min as u32, second: t.tm_sec as u32 }
}

#[cfg(windows)]
pub fn now() -> Local {
    // SAFETY: only writes to the memory given
    let t = unsafe {
        let mut out = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut out);
        out
    };
    Local { year: t.wYear as i32, month: t.wMonth as u32, day: t.wDay as u32, hour: t.wHour as u32, minute: t.wMinute as u32, second: t.wSecond as u32 }
}

/// 21:14:09
pub fn time() -> String {
    let t = now();
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

/// 2026-12-27_21-14-09, for names of files
pub fn stamp() -> String {
    let t = now();
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}
