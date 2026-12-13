use super::*;
use sha2::{Digest, Sha256};

fn account(scope: &ProjectScope) -> String {
    format!("{:x}", Sha256::digest(scope.selector().as_bytes()))
}

pub(crate) struct HostCredentialProvider;

impl ProjectCredentialProvider for HostCredentialProvider {
    fn lookup(&self, scope: &ProjectScope) -> PlanHttpClientResult<Option<Zeroizing<String>>> {
        lookup(scope)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn lookup(scope: &ProjectScope) -> PlanHttpClientResult<Option<Zeroizing<String>>> {
    let account = account(scope);
    #[cfg(target_os = "macos")]
    let output = std::process::Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            CREDENTIAL_SERVICE,
            "-a",
            &account,
            "-w",
        ])
        .output();
    #[cfg(target_os = "linux")]
    let output = std::process::Command::new("/usr/bin/secret-tool")
        .args(["lookup", "service", CREDENTIAL_SERVICE, "account", &account])
        .output();
    let Ok(output) = output else { return Ok(None) };
    if !output.status.success() {
        return Ok(None);
    }
    // Host stderr is never included in diagnostics. Read the credential only in memory.
    let bytes = Zeroizing::new(output.stdout);
    let value = std::str::from_utf8(&bytes).map_err(|_| {
        PlanHttpClientError::Invalid("The host project credential is not UTF-8.".into())
    })?;
    Ok(Some(Zeroizing::new(
        value.trim_end_matches(['\r', '\n']).to_owned(),
    )))
}

#[cfg(windows)]
fn lookup(scope: &ProjectScope) -> PlanHttpClientResult<Option<Zeroizing<String>>> {
    use windows_sys::Win32::Security::Credentials::{
        CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
    };
    let target = format!("{CREDENTIAL_SERVICE}:{}", account(scope))
        .encode_utf16()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let mut item: *mut CREDENTIALW = std::ptr::null_mut();
    // CredReadW owns this allocation until the matching CredFree below.
    if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut item) } == 0 {
        return Ok(None);
    }
    if item.is_null() {
        return Ok(None);
    }
    let result = unsafe {
        let item_ref = &*item;
        if item_ref.CredentialBlob.is_null() || item_ref.CredentialBlobSize == 0 {
            CredFree(item.cast());
            return Err(PlanHttpClientError::Invalid(
                "The host project credential is empty.".into(),
            ));
        }
        let bytes = std::slice::from_raw_parts_mut(
            item_ref.CredentialBlob,
            item_ref.CredentialBlobSize as usize,
        );
        let decoded = if bytes.len() % 2 == 0 {
            let units = Zeroizing::new(
                bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>(),
            );
            String::from_utf16(&units).ok().map(|value| {
                let mut value = Zeroizing::new(value);
                while value.ends_with('\0') {
                    value.pop();
                }
                value
            })
        } else {
            None
        };
        bytes.fill(0);
        CredFree(item.cast());
        decoded
    };
    result.map(Some).ok_or_else(|| {
        PlanHttpClientError::Invalid("The host project credential is not valid text.".into())
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn lookup(_scope: &ProjectScope) -> PlanHttpClientResult<Option<Zeroizing<String>>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_account_keys_preserve_path_case_and_canonical_origin() {
        let scope = |url| ProjectScope::from_base(url, true).unwrap();
        assert_eq!(
            account(&scope("https://EXAMPLE.test:443/a")),
            account(&scope("https://example.test/a/"))
        );
        assert_ne!(
            account(&scope("https://example.test/A/")),
            account(&scope("https://example.test/a/"))
        );
        assert_ne!(
            account(&scope("https://example.test/a/")),
            account(&scope("https://example.test/ab/"))
        );
        assert_ne!(
            account(&scope("https://example.test/a/")),
            account(&scope("https://other.test/a/"))
        );
    }
}
