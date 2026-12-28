use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_REVISION, ACL_SIZE_INFORMATION, AclSizeInformation, AddAccessAllowedAceEx,
    CopySid, CreateWellKnownSid, DACL_SECURITY_INFORMATION, GetAce, GetAclInformation, GetLengthSid,
    GetSecurityDescriptorControl, GetTokenInformation, INHERIT_ONLY_ACE, InitializeAcl, InitializeSecurityDescriptor,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SECURITY_MAX_SID_SIZE,
    SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER, TokenUser, WELL_KNOWN_SID_TYPE,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
use windows_sys::Win32::System::SystemServices::{
    ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE, SECURITY_DESCRIPTOR_REVISION,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub const MODE: u32 = 0o600;

pub fn wanted(mode: u32) -> bool {
    mode & 0o077 == 0
}

fn check(ok: windows_sys::core::BOOL) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sid([u32; SECURITY_MAX_SID_SIZE as usize / 4]);

impl Sid {
    fn ptr(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast()
    }

    unsafe fn copy(sid: PSID) -> io::Result<Sid> {
        let mut out = Sid([0; SECURITY_MAX_SID_SIZE as usize / 4]);
        check(unsafe { CopySid(SECURITY_MAX_SID_SIZE, out.0.as_mut_ptr().cast(), sid) })?;
        Ok(out)
    }

    pub fn well_known(kind: WELL_KNOWN_SID_TYPE) -> io::Result<Sid> {
        let mut out = Sid([0; SECURITY_MAX_SID_SIZE as usize / 4]);
        let mut size = SECURITY_MAX_SID_SIZE;
        check(unsafe { CreateWellKnownSid(kind, null_mut(), out.0.as_mut_ptr().cast(), &mut size) })?;
        Ok(out)
    }

    fn user() -> io::Result<Sid> {
        let mut token: HANDLE = null_mut();
        check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut data = [0u64; 16];
        let mut size = 0;
        check(unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                data.as_mut_ptr().cast(),
                size_of_val(&data) as u32,
                &mut size,
            )
        })?;
        unsafe { Sid::copy((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
    }
}

pub fn trustees() -> io::Result<[Sid; 3]> {
    Ok([Sid::well_known(WinLocalSystemSid)?, Sid::well_known(WinBuiltinAdministratorsSid)?, Sid::user()?])
}

pub struct Descriptor {
    descriptor: SECURITY_DESCRIPTOR,
    _list: Vec<u32>,
}

impl Descriptor {
    // PORT(choice): an owner-only file on Windows is made with a protected DACL (SE_DACL_PROTECTED: no entry from its
    // folder, then or later) of three entries, SYSTEM, BUILTIN\Administrators and the process token's user, each
    // FILE_ALL_ACCESS without inheritance flags: the convention of Microsoft's Win32-OpenSSH for a file made with a Unix
    // mode (`D:PAI(A;;FA;;;BA)(A;;FA;;;SY)` and the user's entry, fileio.c createFile_flags_setup) and of Microsoft
    // Learn's OpenSSH key page (`icacls /inheritance:r /grant Administrators:F /grant SYSTEM:F`); SYSTEM and the
    // Administrators are Windows' root, who reads a 0600 file on Unix too. Without it the file took its folder's ACL,
    // and an install outside the profile (ssx-install gives Users read there) let every local user read
    // session.json's refresh token. The console's FATX storage kept no access lists at all.
    pub fn new() -> io::Result<Descriptor> {
        let trustees = trustees()?;
        let sids: usize = trustees.iter().map(|s| unsafe { GetLengthSid(s.ptr()) } as usize).sum();
        let size = size_of::<ACL>() + trustees.len() * (size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>()) + sids;
        let mut list = vec![0u32; size.div_ceil(4)];
        let acl: *mut ACL = list.as_mut_ptr().cast();
        check(unsafe { InitializeAcl(acl, size_of_val(list.as_slice()) as u32, ACL_REVISION) })?;
        for sid in &trustees {
            check(unsafe { AddAccessAllowedAceEx(acl, ACL_REVISION, 0, FILE_ALL_ACCESS, sid.ptr()) })?;
        }
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let at: PSECURITY_DESCRIPTOR = (&raw mut descriptor).cast();
        check(unsafe { InitializeSecurityDescriptor(at, SECURITY_DESCRIPTOR_REVISION) })?;
        check(unsafe { SetSecurityDescriptorDacl(at, 1, acl, 0) })?;
        check(unsafe { SetSecurityDescriptorControl(at, SE_DACL_PROTECTED, SE_DACL_PROTECTED) })?;
        Ok(Descriptor { descriptor, _list: list })
    }

    pub fn as_ptr(&self) -> *const SECURITY_DESCRIPTOR {
        &self.descriptor
    }

    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.as_ptr().cast_mut().cast(),
            bInheritHandle: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: u8,
    pub flags: u8,
    pub mask: u32,
    pub sid: Option<Sid>,
}

#[derive(Debug)]
pub struct Dacl {
    pub protected: bool,
    pub entries: Option<Vec<Entry>>,
}

impl Dacl {
    pub fn keeps_to(&self, trustees: &[Sid]) -> bool {
        let Some(entries) = &self.entries else { return false };
        let grants = |e: &Entry| e.mask != 0 && u32::from(e.flags) & INHERIT_ONLY_ACE == 0;
        self.protected
            && entries.iter().all(|e| match u32::from(e.kind) {
                ACCESS_DENIED_ACE_TYPE => true,
                ACCESS_ALLOWED_ACE_TYPE => !grants(e) || e.sid.is_some_and(|s| trustees.contains(&s)),
                _ => false,
            })
    }
}

pub fn dacl(file: &File) -> io::Result<Dacl> {
    let (mut list, mut descriptor): (*mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
    let r = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut list,
            null_mut(),
            &mut descriptor,
        )
    };
    if r != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    let descriptor = Local(descriptor);
    let (mut control, mut revision) = (0u16, 0u32);
    check(unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) })?;
    let protected = control & SE_DACL_PROTECTED != 0;
    if list.is_null() {
        return Ok(Dacl { protected, entries: None });
    }
    let mut size = ACL_SIZE_INFORMATION::default();
    check(unsafe {
        GetAclInformation(list, (&raw mut size).cast(), size_of::<ACL_SIZE_INFORMATION>() as u32, AclSizeInformation)
    })?;
    let mut entries = Vec::with_capacity(size.AceCount as usize);
    for i in 0..size.AceCount {
        let mut ace: *mut c_void = null_mut();
        check(unsafe { GetAce(list, i, &mut ace) })?;
        let header = unsafe { *ace.cast::<ACE_HEADER>() };
        let kind = u32::from(header.AceType);
        let (mask, sid) = if kind == ACCESS_ALLOWED_ACE_TYPE || kind == ACCESS_DENIED_ACE_TYPE {
            let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
            unsafe { ((*ace).Mask, Some(Sid::copy((&raw const (*ace).SidStart).cast_mut().cast())?)) }
        } else {
            (0, None)
        };
        entries.push(Entry { kind: header.AceType, flags: header.AceFlags, mask, sid });
    }
    Ok(Dacl { protected, entries: Some(entries) })
}

pub fn create(path: &std::path::Path) -> io::Result<File> {
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_FLAG_OPEN_REPARSE_POINT};
    let path = super::verbatim(path)?;
    let descriptor = Descriptor::new()?;
    let attributes = descriptor.attributes();
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            super::SHARE_ALL,
            &attributes,
            CREATE_NEW,
            FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}

#[cfg(feature = "cap-std")]
pub fn create_in(dir: &impl AsRawHandle, name: &std::ffi::OsStr) -> io::Result<File> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_CREATE, FILE_NON_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
    };
    use windows_sys::Win32::Foundation::{
        GENERIC_READ, GENERIC_WRITE, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_READ_ATTRIBUTES, SYNCHRONIZE};
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    let wide: Vec<u16> = name.encode_wide().collect();
    let separator = |c: &u16| *c == 0 || *c == u16::from(b'\\') || *c == u16::from(b'/');
    if wide.is_empty() || name == "." || name == ".." || wide.iter().any(separator) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not one name in the folder"));
    }
    let length = u16::try_from(wide.len() * 2)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a name too long for the folder"))?;
    let object = UNICODE_STRING { Length: length, MaximumLength: length, Buffer: wide.as_ptr().cast_mut() };
    let descriptor = Descriptor::new()?;
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: dir.as_raw_handle(),
        ObjectName: &object,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: descriptor.as_ptr(),
        SecurityQualityOfService: std::ptr::null(),
    };
    let (mut handle, mut status): (HANDLE, IO_STATUS_BLOCK) = (null_mut(), IO_STATUS_BLOCK::default());
    let access = GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE | FILE_READ_ATTRIBUTES;
    let options = FILE_NON_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_REPARSE_POINT;
    let result = unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut status,
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            super::SHARE_ALL,
            FILE_CREATE,
            options,
            std::ptr::null(),
            0,
        )
    };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(result) } as i32));
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}
