use std::ptr;
use std::sync::Mutex;

use windows::Security::Credentials::UI::{
    UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::{
    IUserConsentVerifierInterop, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
};
use windows::core::HSTRING;
use windows_future::IAsyncOperation;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows_sys::core::w;
use zeroize::{Zeroize, Zeroizing};

use crate::locale::Message;

use super::{Availability, Ceremony, FAILED, IO_ERROR, OUTDATED, UNAVAILABLE};

type Consent = IAsyncOperation<UserConsentVerificationResult>;
pub(super) type ActiveConsent = Mutex<Option<Consent>>;

struct Runtime;

impl Runtime {
    fn new() -> Result<Self, Message> {
        // SAFETY: The worker initializes its WinRT apartment before using WinRT.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| UNAVAILABLE)?;
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: This worker successfully initialized WinRT in Runtime::new.
        unsafe { RoUninitialize() };
    }
}

pub(super) fn availability() -> Availability {
    let Ok(_runtime) = Runtime::new() else {
        return Availability::Failed;
    };
    match UserConsentVerifier::CheckAvailabilityAsync().and_then(|check| check.join()) {
        Ok(UserConsentVerifierAvailability::Available) => Availability::Available,
        Ok(UserConsentVerifierAvailability::NotConfiguredForUser) => Availability::NotConfigured,
        Ok(
            UserConsentVerifierAvailability::DeviceNotPresent
            | UserConsentVerifierAvailability::DisabledByPolicy,
        ) => Availability::Unavailable,
        _ => Availability::Failed,
    }
}

pub(super) fn confirm(window: isize, ceremony: &Ceremony) -> Result<(), Message> {
    let _runtime = Runtime::new()?;
    let interop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
        .map_err(|_| UNAVAILABLE)?;
    let message = HSTRING::from(ceremony.0.locale.text("hello_confirm_prompt"));
    let consent: Consent = {
        let mut active = ceremony.0.consent.lock().expect("consent lock");
        ceremony.check()?;
        // SAFETY: The application passes the live HWND of the window requesting access.
        let consent: Consent =
            unsafe { interop.RequestVerificationForWindowAsync(HWND(window as *mut _), &message) }
                .map_err(|error| {
                    Message::new("hello_failed_with_code").with("code", error.code().to_string())
                })?;
        *active = Some(consent.clone());
        consent
    };
    let result = consent.join();
    ceremony.0.consent.lock().expect("consent lock").take();
    ceremony.check()?;
    match result {
        Ok(UserConsentVerificationResult::Verified) => Ok(()),
        Ok(UserConsentVerificationResult::Canceled) => Err(Message::new("hello_cancelled")),
        Ok(
            UserConsentVerificationResult::DeviceNotPresent
            | UserConsentVerificationResult::NotConfiguredForUser
            | UserConsentVerificationResult::DisabledByPolicy,
        ) => Err(UNAVAILABLE),
        Ok(_) => Err(FAILED),
        Err(error) => {
            Err(Message::new("hello_failed_with_code").with("code", error.code().to_string()))
        }
    }
}

struct ProtectedData(CRYPT_INTEGER_BLOB);

impl ProtectedData {
    fn bytes(&self) -> &[u8] {
        // SAFETY: The value owns the nonempty buffer allocated by DPAPI.
        unsafe { std::slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) }
    }
}

impl Drop for ProtectedData {
    fn drop(&mut self) {
        // SAFETY: The value exclusively owns the writable buffer allocated by DPAPI.
        unsafe {
            std::slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize).zeroize();
            LocalFree(self.0.pbData.cast());
        }
    }
}

pub(super) fn protect(key: &mut [u8; 32]) -> Result<Vec<u8>, Message> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: 32,
        pbData: key.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI receives a live input and writable output structure.
    let success = unsafe {
        CryptProtectData(
            &input,
            w!("TockPaste"),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if success == 0 || output.pbData.is_null() || output.cbData == 0 {
        return Err(IO_ERROR);
    }
    Ok(ProtectedData(output).bytes().to_vec())
}

pub(super) fn unprotect(protected: &[u8]) -> Result<Zeroizing<[u8; 32]>, Message> {
    let mut encrypted = protected.to_vec();
    let input = CRYPT_INTEGER_BLOB {
        cbData: encrypted.len() as u32,
        pbData: encrypted.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI receives a live input and writable output structure.
    let success = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if success == 0 || output.pbData.is_null() || output.cbData == 0 {
        return Err(OUTDATED);
    }
    let output = ProtectedData(output);
    if output.bytes().len() != 32 {
        return Err(OUTDATED);
    }
    let mut key = Zeroizing::new([0; 32]);
    key.copy_from_slice(output.bytes());
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_recovers_the_original_key_and_rejects_modified_data() {
        let mut key = [87; 32];
        let mut protected = protect(&mut key).unwrap();
        assert_eq!(*unprotect(&protected).unwrap(), key);
        let last = protected.last_mut().unwrap();
        *last ^= 1;
        assert!(unprotect(&protected).is_err());
    }
}
