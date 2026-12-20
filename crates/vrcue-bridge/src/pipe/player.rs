//! The executable in VRChat's LocalLow folder inherits low integrity. Only
//! the player pipe accepts that integrity level. Both pipes are local, each
//! request is authenticated against the calling image before deserialization,
//! and all management commands stay on a separate normal-integrity pipe.
use std::{io, mem::size_of, ptr};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_GROUPS, TOKEN_QUERY, TokenLogonSid,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

fn logon_sid() -> io::Result<String> {
    // TOKEN_GROUPS contains a single logon SID in this information class.
    // Use aligned, owned storage and fail closed if Windows needs more space.
    let mut buffer = [0usize; 128];
    let mut bytes = 0;
    let mut token = ptr::null_mut();
    let mut string = ptr::null_mut();
    // SAFETY: the token handle is closed once. GetTokenInformation only writes
    // within buffer; the SID referenced by its first entry lives in buffer.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let ok = GetTokenInformation(
            token,
            TokenLogonSid,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut bytes,
        );
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(error);
        }
        if (bytes as usize) < size_of::<TOKEN_GROUPS>() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let groups = &*buffer.as_ptr().cast::<TOKEN_GROUPS>();
        if groups.GroupCount != 1 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if ConvertSidToStringSidW(groups.Groups[0].Sid, &mut string) == 0 {
            return Err(io::Error::last_os_error());
        }
        // The system owns the NUL-terminated allocation until LocalFree.
        let mut len = 0;
        while *string.add(len) != 0 {
            len += 1
        }
        let value = String::from_utf16(std::slice::from_raw_parts(string, len));
        LocalFree(string.cast());
        value.map_err(|_| io::ErrorKind::InvalidData.into())
    }
}

pub(super) fn create(options: &ServerOptions, name: &str) -> io::Result<NamedPipeServer> {
    // Limit access to the logon SID, including on machines with multiple
    // simultaneous sessions for the same account. Do not inherit a public ACE.
    let sddl = format!("D:P(A;;GRGW;;;{})S:(ML;;NW;;;LW)", logon_sid()?);
    let sddl: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut descriptor = ptr::null_mut();
    // SAFETY: SDDL is NUL terminated. CreateNamedPipe copies the descriptor
    // during the synchronous create call. The handle is non-inheritable.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let result = options
            .create_with_security_attributes_raw(name, ptr::from_mut(&mut attributes).cast());
        LocalFree(descriptor);
        result
    }
}
