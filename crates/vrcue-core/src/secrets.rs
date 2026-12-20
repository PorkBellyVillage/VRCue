//! Only origin URLs and optional YouTube credentials need to survive restarts.
//! No cleartext secrets go into UI snapshots, command-line logs or exports.
#[cfg(not(windows))]
use crate::i18n::text;
use anyhow::Result;

#[cfg(windows)]
fn transform(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_ptr() as *mut _,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: data remains live during the call, output is owned by DPAPI until LocalFree.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(v)
    }
}
#[cfg(not(windows))]
fn transform(_data: &[u8], _protect: bool) -> Result<Vec<u8>> {
    anyhow::bail!(text::windows_encryption())
}
pub fn protect(value: &str) -> Result<String> {
    Ok(hex::encode(transform(value.as_bytes(), true)?))
}
pub fn reveal(encoded: &str) -> Result<String> {
    Ok(String::from_utf8(transform(
        &hex::decode(encoded)?,
        false,
    )?)?)
}

#[cfg(all(test, windows))]
#[test]
fn roundtrip() {
    let v = protect("session-test").unwrap();
    assert!(!v.contains("session-test"));
    assert_eq!(reveal(&v).unwrap(), "session-test");
    assert!(reveal("broken").is_err());
}
