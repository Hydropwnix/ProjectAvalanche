use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
    SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::machine::{Machine, Real};
use crate::place::{is_below, resolve};

struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

pub(super) fn own(folder: &Path) -> io::Result<bool> {
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from).and_then(|dir| resolve(&dir).ok());
    if profile.is_some_and(|profile| is_below(folder, &profile)) || !Real.volume(folder)?.keeps_rights {
        return Ok(false);
    }
    let user = user()?;
    let list = format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{user})(A;OICI;FRFX;;;BU)");
    let list: Vec<u16> = list.encode_utf16().chain([0]).collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            list.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if made == 0 {
        return Err(io::Error::last_os_error());
    }
    let descriptor = Local(descriptor);
    let (mut present, mut acl, mut defaulted) = (0, std::ptr::null_mut::<ACL>(), 0);
    if unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let set = unsafe {
        SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            acl,
            std::ptr::null(),
        )
    };
    if set == ERROR_SUCCESS { Ok(true) } else { Err(io::Error::from_raw_os_error(set as i32)) }
}

fn user() -> io::Result<String> {
    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut data = [0u64; 32];
    let mut size = 0;
    let read = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut size,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut text: *mut u16 = std::ptr::null_mut();
    if unsafe { ConvertSidToStringSidW((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let text = Local(text.cast());
    let start: *const u16 = text.0.cast();
    let wide = unsafe { std::slice::from_raw_parts(start, (0..).take_while(|&n| *start.add(n) != 0).count()) };
    OsString::from_wide(wide).into_string().map_err(|_| io::ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::tests::Scratch;

    #[test]
    fn a_folder_outside_the_profile_gets_rights_of_its_own() {
        assert!(user().unwrap().starts_with("S-1-5-"));
        let s = Scratch::new("rights");
        assert!(!own(s.path()).unwrap());
        let Some(drive) = std::env::var_os("SystemDrive") else { return };
        let outside = PathBuf::from(format!("{}\\ssx-install rights {}", drive.display(), std::process::id()));
        std::fs::create_dir(&outside).unwrap();
        let set = own(&outside);
        let written = std::fs::write(outside.join("a"), b"");
        std::fs::remove_dir_all(&outside).unwrap();
        assert!(set.unwrap(), "an NTFS drive keeps rights");
        written.unwrap();
    }
}
