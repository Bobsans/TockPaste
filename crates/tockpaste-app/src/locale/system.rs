#[cfg(windows)]
pub(super) fn preferred_languages() -> Vec<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

    let mut count = 0;
    let mut length = 0;
    // SAFETY: A null buffer with zero length queries the required number of UTF-16 units.
    if unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, null_mut(), &mut length)
    } == 0
        || length == 0
    {
        return Vec::new();
    }

    let mut buffer = vec![0_u16; length as usize];
    // SAFETY: The buffer is writable and has the capacity reported in length.
    if unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            buffer.as_mut_ptr(),
            &mut length,
        )
    } == 0
    {
        return Vec::new();
    }
    buffer
        .split(|unit| *unit == 0)
        .take(count as usize)
        .filter_map(|tag| String::from_utf16(tag).ok())
        .collect()
}

#[cfg(target_os = "macos")]
pub(super) fn preferred_languages() -> Vec<String> {
    use std::ffi::CStr;

    use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex};
    use core_foundation_sys::base::CFRelease;
    use core_foundation_sys::locale::CFLocaleCopyPreferredLanguages;
    use core_foundation_sys::string::{CFStringGetCString, kCFStringEncodingUTF8};

    // SAFETY: A non-null result is an owned array of language identifiers as CFStrings.
    let languages = unsafe { CFLocaleCopyPreferredLanguages() };
    if languages.is_null() {
        return Vec::new();
    }
    let mut tags = Vec::new();
    // SAFETY: The array is live, the indices are in bounds, and the conversion buffer is writable.
    unsafe {
        for index in 0..CFArrayGetCount(languages) {
            let language = CFArrayGetValueAtIndex(languages, index).cast();
            let mut buffer = [0; 128];
            if CFStringGetCString(
                language,
                buffer.as_mut_ptr(),
                buffer.len() as isize,
                kCFStringEncodingUTF8,
            ) != 0
                && let Ok(tag) = CStr::from_ptr(buffer.as_ptr()).to_str()
            {
                tags.push(tag.to_owned());
            }
        }
        CFRelease(languages.cast());
    }
    tags
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn preferred_languages() -> Vec<String> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty());
    if locale.as_deref().is_some_and(|locale| {
        let tag = locale.split(['.', '@']).next().unwrap_or_default();
        matches!(tag, "C" | "POSIX")
    }) {
        return Vec::new();
    }
    let preferred = std::env::var("LANGUAGE").unwrap_or_default();
    preferred
        .split(':')
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .chain(locale)
        .collect()
}
