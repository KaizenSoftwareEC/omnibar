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

#[cfg(windows)]
fn font_family_from_value_name(raw: &str) -> Option<String> {
    let mut name = raw.trim().to_string();
    for suffix in [" (TrueType)", " (OpenType)"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
        }
    }
    loop {
        let mut changed = false;
        for style in [
            " Negrita Cursiva",
            " Negrita",
            " Cursiva",
            " Bold Italic",
            " Bold",
            " Italic",
            " Oblique",
            " Semibold",
            " Extralight",
            " Ultralight",
            " Light",
            " Medium",
            " Regular",
            " Thin",
            " Heavy",
            " Condensed",
            " Narrow",
            " Roman",
            " Book",
        ] {
            if let Some(stripped) = name.strip_suffix(style) {
                if !stripped.is_empty() {
                    name = stripped.to_string();
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

#[cfg(windows)]
fn windows_list_fonts() -> Vec<String> {
    let mut families = std::collections::BTreeSet::new();
    for hive in [
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
        r"HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
    ] {
        if let Ok(out) = std::process::Command::new("reg.exe")
            .args(["query", hive])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let Some(idx) = line.find("REG_SZ") else {
                    continue;
                };
                if let Some(family) = font_family_from_value_name(line[..idx].trim()) {
                    families.insert(family);
                }
            }
        }
    }
    families.into_iter().collect()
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
