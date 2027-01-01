use serde::Serialize;
use std::io;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ELEVATION_REQUIRED, ERROR_FILE_NOT_FOUND, ERROR_LOCK_VIOLATION,
    ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, ERROR_STOPPED_ON_SYMLINK, WIN32_ERROR,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ErrorCode {
    StillInstalled,
    Protected,
    AccessDenied,
    InUse,
    NotFound,
    Stale,
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn protected(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Protected, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Other, message)
    }
}

/// Maps the numeric OS code, never the text, because Windows localizes the text.
impl From<io::Error> for AppError {
    fn from(error: io::Error) -> Self {
        let code = match error.raw_os_error().map(|c| WIN32_ERROR(c as u32)) {
            Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => ErrorCode::NotFound,
            Some(ERROR_ACCESS_DENIED | ERROR_ELEVATION_REQUIRED) => ErrorCode::AccessDenied,
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => ErrorCode::InUse,
            Some(ERROR_STOPPED_ON_SYMLINK) => ErrorCode::Protected,
            _ => ErrorCode::Other,
        };
        Self::new(code, error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_codes_map_to_error_codes() {
        for (os, expected) in [
            (2, ErrorCode::NotFound),
            (3, ErrorCode::NotFound),
            (5, ErrorCode::AccessDenied),
            (740, ErrorCode::AccessDenied),
            (32, ErrorCode::InUse),
            (33, ErrorCode::InUse),
            (681, ErrorCode::Protected),
            (87, ErrorCode::Other),
            (1018, ErrorCode::Other),
        ] {
            let error = AppError::from(io::Error::from_raw_os_error(os));
            assert_eq!(error.code, expected, "OS error {os}");
        }
    }

    #[test]
    fn code_is_serialized_by_name() {
        let json = serde_json::to_value(AppError::new(ErrorCode::StillInstalled, "x")).unwrap();
        assert_eq!(json["code"], "StillInstalled");
    }
}
