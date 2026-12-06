//! Shared validation helpers mirroring Rails/legacy validators.

/// `MYSQL_UNICODE_BLOB_LIMIT` (lib/github/config/mysql.rb:253).
pub const MYSQL_UNICODE_BLOB_LIMIT: usize = 262_144;

/// Message of `GitVault::Validations::BytesizeValidator` for `maximum:` without
/// a custom message: the byte limit divided by four, as characters
/// (lib/github/validations/bytesize.rb:27-31).
pub fn bytesize_message(max_bytes: usize) -> String {
    format!("is too long (maximum is {} characters)", max_bytes / 4)
}

/// Rails `length: { maximum: }` default message.
pub fn length_message(max_chars: usize) -> String {
    format!("is too long (maximum is {max_chars} characters)")
}

/// Rails `blank?`: empty or whitespace only.
pub fn is_blank(s: &str) -> bool {
    s.trim().is_empty()
}
