//! `SecureRandom` equivalents over the OS random source.

/// `SecureRandom.hex(n)`: `2 * n` lowercase hex characters.
pub fn hex(n: usize) -> String {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).expect("OS random source");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// `SecureRandom.alphanumeric(n)`.
pub fn alphanumeric(n: usize) -> String {
    gitvault_auth::format::random_alphanumeric(n)
}

#[cfg(test)]
mod tests {
    #[test]
    fn lengths() {
        assert_eq!(super::hex(10).len(), 20);
        assert_eq!(super::alphanumeric(70).len(), 70);
    }
}
