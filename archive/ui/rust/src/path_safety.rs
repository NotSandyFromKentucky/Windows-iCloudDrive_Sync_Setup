use std::path::{Component, Path};

pub(crate) fn valid_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path.to_str().is_none()
        || path.as_os_str().len() > 32000
        || path.components().any(|component| match component {
            Component::ParentDir => true,
            Component::Normal(name) => name.to_str().is_none_or(|name| {
                name.contains([':', '\0', '*', '?', '"', '<', '>', '|'])
                    || name.ends_with(['.', ' '])
            }),
            _ => false,
        })
    {
        Err("Enter an absolute folder path without parent components, then review again.".into())
    } else {
        Ok(())
    }
}

fn ordinal(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    // Windows paths are case-insensitive. Keep the comparison allocation local
    // to each component so callers can validate without building normalized paths.
    let a_bytes = a.as_encoded_bytes();
    let b_bytes = b.as_encoded_bytes();
    if a_bytes.len() != b_bytes.len() {
        return false;
    }
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a.components().count() == b.components().count() && within(a, b)
}

pub(crate) fn within(path: &Path, root: &Path) -> bool {
    if path.components().count() < root.components().count() {
        return false;
    }
    path.components()
        .zip(root.components())
        .all(|(a, b)| ordinal(a.as_os_str(), b.as_os_str()))
}

#[cfg(test)]
mod tests {
    use super::{same_path, valid_path, within};
    use std::path::Path;

    #[test]
    fn path_validation_rejects_relative_parent_and_unsafe_names() {
        assert!(valid_path(Path::new("C:\\Drive\\Desktop")).is_ok());
        assert!(valid_path(Path::new("relative")).is_err());
        assert!(valid_path(Path::new("C:\\Drive\\..\\Desktop")).is_err());
        assert!(valid_path(Path::new("C:\\Drive\\bad.")).is_err());
    }

    #[test]
    fn containment_is_case_insensitive_and_component_bounded() {
        assert!(same_path(Path::new("C:\\É"), Path::new("c:\\é")));
        assert!(within(
            Path::new("C:\\Drive\\Desktop"),
            Path::new("c:\\drive")
        ));
        assert!(!within(
            Path::new("C:\\DriveOther\\Desktop"),
            Path::new("C:\\Drive")
        ));
    }
}
