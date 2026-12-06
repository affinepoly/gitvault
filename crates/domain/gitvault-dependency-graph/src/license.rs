//! SPDX license expression checks, standing in for the `spdx` gem's
//! `Spdx.valid?` that the SBOM generator calls
//! (`lib/dependency_graph/sbom/spdx/spdx_package.rb:91`, `spdx_document.rb:102`).
//!
//! The grammar is complete (ids with `+`, `WITH` exceptions, `AND`/`OR`,
//! parentheses, `LicenseRef-`/`DocumentRef-` references, `NONE` and
//! `NOASSERTION`), but the license list is the common subset below, not the
//! full SPDX list the gem ships. Unknown ids are invalid and are left out of
//! the SBOM, as legacy does for ids it does not know.

const LICENSES: &[&str] = &[
    "0BSD", "AFL-3.0", "AGPL-1.0", "AGPL-3.0", "AGPL-3.0-only", "AGPL-3.0-or-later", "Apache-1.0", "Apache-1.1",
    "Apache-2.0", "APSL-2.0", "Artistic-1.0", "Artistic-2.0", "BlueOak-1.0.0", "BSD-1-Clause", "BSD-2-Clause",
    "BSD-2-Clause-Patent", "BSD-3-Clause", "BSD-3-Clause-Clear", "BSD-4-Clause", "BSL-1.0", "BUSL-1.1",
    "CAL-1.0", "CC-BY-3.0", "CC-BY-4.0", "CC-BY-SA-3.0", "CC-BY-SA-4.0", "CC-BY-NC-4.0", "CC0-1.0",
    "CDDL-1.0", "CDDL-1.1", "CECILL-2.1", "CPL-1.0", "ECL-2.0", "EFL-2.0", "EPL-1.0", "EPL-2.0", "EUPL-1.1",
    "EUPL-1.2", "GFDL-1.3", "GFDL-1.3-only", "GFDL-1.3-or-later", "GPL-1.0", "GPL-1.0-only",
    "GPL-1.0-or-later", "GPL-2.0", "GPL-2.0-only", "GPL-2.0-or-later", "GPL-3.0", "GPL-3.0-only",
    "GPL-3.0-or-later", "HPND", "ICU", "ISC", "LGPL-2.0", "LGPL-2.0-only", "LGPL-2.0-or-later", "LGPL-2.1",
    "LGPL-2.1-only", "LGPL-2.1-or-later", "LGPL-3.0", "LGPL-3.0-only", "LGPL-3.0-or-later", "LPPL-1.3c",
    "MIT", "MIT-0", "MPL-1.0", "MPL-1.1", "MPL-2.0", "MPL-2.0-no-copyleft-exception", "MS-PL", "MS-RL",
    "MulanPSL-2.0", "NCSA", "ODbL-1.0", "OFL-1.1", "OpenSSL", "OSL-3.0", "PHP-3.0", "PHP-3.01", "PostgreSQL",
    "PSF-2.0", "Python-2.0", "Ruby", "Unicode-3.0", "Unicode-DFS-2016", "Unlicense", "UPL-1.0", "Vim",
    "W3C", "WTFPL", "X11", "Zlib", "ZPL-2.1",
];

const EXCEPTIONS: &[&str] = &[
    "Autoconf-exception-3.0", "Bison-exception-2.2", "Classpath-exception-2.0", "GCC-exception-3.1",
    "LLVM-exception", "OpenJDK-assembly-exception-1.0", "Font-exception-2.0", "Qt-GPL-exception-1.0",
    "Linux-syscall-note", "Swift-exception",
];

fn is_ref(t: &str) -> bool {
    let idstring = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if let Some(r) = t.strip_prefix("LicenseRef-") {
        return idstring(r);
    }
    if let Some(r) = t.strip_prefix("DocumentRef-") {
        if let Some((doc, lic)) = r.split_once(':') {
            return idstring(doc) && lic.strip_prefix("LicenseRef-").is_some_and(idstring);
        }
    }
    false
}

fn is_license_id(t: &str) -> bool {
    let t = t.strip_suffix('+').unwrap_or(t);
    LICENSES.iter().any(|l| l.eq_ignore_ascii_case(t)) || is_ref(t)
}

fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' | ')' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

struct P<'a> {
    t: &'a [String],
    i: usize,
}

impl P<'_> {
    fn peek(&self) -> Option<&str> {
        self.t.get(self.i).map(String::as_str)
    }
    fn op(&self, name: &str) -> bool {
        self.peek().is_some_and(|t| t.eq_ignore_ascii_case(name))
    }
    // expr := term (OR term)*
    fn expr(&mut self) -> bool {
        if !self.term() {
            return false;
        }
        while self.op("OR") {
            self.i += 1;
            if !self.term() {
                return false;
            }
        }
        true
    }
    // term := factor (AND factor)*
    fn term(&mut self) -> bool {
        if !self.factor() {
            return false;
        }
        while self.op("AND") {
            self.i += 1;
            if !self.factor() {
                return false;
            }
        }
        true
    }
    // factor := '(' expr ')' | id [WITH exception]
    fn factor(&mut self) -> bool {
        match self.peek() {
            Some("(") => {
                self.i += 1;
                if !self.expr() || self.peek() != Some(")") {
                    return false;
                }
                self.i += 1;
                true
            }
            Some(id) if is_license_id(id) => {
                self.i += 1;
                if self.op("WITH") {
                    self.i += 1;
                    match self.peek() {
                        Some(e) if EXCEPTIONS.iter().any(|x| x.eq_ignore_ascii_case(e)) => self.i += 1,
                        _ => return false,
                    }
                }
                true
            }
            _ => false,
        }
    }
}

/// `Spdx.valid?(expression)`.
pub fn is_valid_expression(expr: &str) -> bool {
    let trimmed = expr.trim();
    if trimmed == "NONE" || trimmed == "NOASSERTION" {
        return true;
    }
    let t = tokens(trimmed);
    if t.is_empty() {
        return false;
    }
    let mut p = P { t: &t, i: 0 };
    p.expr() && p.i == t.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions() {
        assert!(is_valid_expression("MIT"));
        assert!(is_valid_expression("mit"));
        assert!(is_valid_expression("(MIT OR Apache-2.0) AND GPL-2.0+ WITH Classpath-exception-2.0"));
        assert!(is_valid_expression("LicenseRef-gitvault-OTHER"));
        assert!(is_valid_expression("NONE"));
        assert!(!is_valid_expression("Not A License"));
        assert!(!is_valid_expression("MIT OR"));
        assert!(!is_valid_expression("(MIT"));
        assert!(!is_valid_expression(""));
    }
}
