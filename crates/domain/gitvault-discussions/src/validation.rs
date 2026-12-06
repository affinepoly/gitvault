//! Validator helpers; the shared ones come from `gitvault_issues::validation`.

pub(crate) use gitvault_issues::validation::{bytesize_message, is_blank, length_message, MYSQL_UNICODE_BLOB_LIMIT};

/// Rails `length: { minimum: }` default message.
pub(crate) fn too_short_message(min: usize) -> String {
    format!("is too short (minimum is {min} character{})", if min == 1 { "" } else { "s" })
}

pub(crate) const BLANK: &str = "can't be blank";
