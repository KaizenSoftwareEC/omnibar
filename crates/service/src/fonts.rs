//! Installed OS font families for the Settings font pickers.

pub fn list_fonts() -> Vec<String> {
    #[cfg(windows)]
    {
        windows_list_fonts()
    }
    #[cfg(not(windows))]
    {
        unix_list_fonts()
    }
}

/// Font families from the Windows system font collection via DirectWrite
/// (no subprocesses). Names are the default-locale family names; the set
/// is deduplicated and sorted.
#[cfg(windows)]
fn windows_list_fonts() -> Vec<String> {
    use std::collections::BTreeSet;
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
    };
    let mut families = BTreeSet::new();
    unsafe {
        let Ok(factory) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else {
            return Vec::new();
        };
        let mut collection = None;
        if factory
            .GetSystemFontCollection(&mut collection, false)
            .is_err()
        {
            return Vec::new();
        }
        let Some(collection) = collection else {
            return Vec::new();
        };
        for index in 0..collection.GetFontFamilyCount() {
            let Ok(family) = collection.GetFontFamily(index) else {
                continue;
            };
            let Ok(names) = family.GetFamilyNames() else {
                continue;
            };
            if let Some(name) = localized_name(&names) {
                let name = name.trim().to_string();
                if !name.is_empty() {
                    families.insert(name);
                }
            }
        }
        families.into_iter().collect()
    }
}

/// Default-locale name from a DirectWrite localized-strings table
/// (index 0 fallback when no default-locale entry exists).
#[cfg(windows)]
fn localized_name(
    names: &windows::Win32::Graphics::DirectWrite::IDWriteLocalizedStrings,
) -> Option<String> {
    unsafe {
        let (mut index, mut exists) = (0u32, windows::core::BOOL::default());
        let _ = names.FindLocaleName(windows::core::w!("en-US"), &mut index, &mut exists);
        if !exists.as_bool() {
            index = 0;
        }
        let len = names.GetStringLength(index).ok()? as usize;
        let mut buf = vec![0u16; len + 1];
        names.GetString(index, &mut buf).ok()?;
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

#[cfg(not(windows))]
fn unix_list_fonts() -> Vec<String> {
    let mut families = std::collections::BTreeSet::new();
    if let Ok(out) = std::process::Command::new("fc-list")
        .args([":", "family"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some(family) = line.split(',').next() {
                let family = family.trim();
                if !family.is_empty() {
                    families.insert(family.to_string());
                }
            }
        }
    }
    families.into_iter().collect()
}
