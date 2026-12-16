//! Input validation. The frontend mirrors these rules, but Rust is authoritative.

#[cfg(test)]
use super::error::RemoteError;
use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::ping_pong::validate_host as validate_host_value;

const MAX_NAME_CHARS: usize = 60;

#[cfg(test)]
pub fn normalize_name(name: &str) -> String {
    name.trim().to_lowercase()
}

pub fn validate_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return Err(AppError::new(
            ErrorCode::InvalidName,
            "name must be 1-60 characters without slashes",
        ));
    }
    Ok(name.to_string())
}

pub fn validate_hostname(value: &str) -> AppResult<String> {
    validate_host_value(value).map(str::to_string)
}

pub fn validate_port(port: u16) -> AppResult<u16> {
    if (1..=65535).contains(&port) {
        Ok(port)
    } else {
        Err(AppError::new(
            ErrorCode::InvalidInput,
            "port must be between 1 and 65535",
        ))
    }
}

pub fn validate_student_id(value: &str) -> AppResult<String> {
    let trimmed = value.trim();
    let valid = !trimmed.is_empty()
        && trimmed.chars().count() <= 40
        && !trimmed.contains("..")
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if valid {
        Ok(trimmed.to_string())
    } else {
        Err(AppError::new(
            ErrorCode::InvalidInput,
            "student identifier must be 1-40 safe characters (letters, digits, -, _, .)",
        ))
    }
}

#[cfg(test)]
pub fn validate_server_name_unique(
    exists: impl FnOnce(&str) -> bool,
    name: &str,
) -> Result<String, RemoteError> {
    let name = validate_name(name)?;
    if exists(&normalize_name(&name)) {
        return Err(RemoteError::DuplicateName);
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_names_for_duplicate_checks() {
        assert_eq!(normalize_name("  Servidor Uno  "), "servidor uno");
        assert!(validate_name("  Servidor Uno ").is_ok());
        assert!(validate_name("   ").is_err());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("a".repeat(61).as_str()).is_err());
    }

    #[test]
    fn rejects_duplicates_case_insensitively() {
        let result = validate_server_name_unique(|key| key == "servidor uno", " Servidor Uno ");
        assert!(matches!(result, Err(RemoteError::DuplicateName)));
    }

    #[test]
    fn validates_host_and_port() {
        assert!(validate_hostname("192.168.1.10").is_ok());
        assert!(validate_hostname("::1").is_ok());
        assert!(validate_hostname("mi.servidor.local").is_ok());
        assert!(validate_hostname("-t").is_err());
        assert!(validate_port(22).is_ok());
        assert!(validate_port(0).is_err());
    }
}
