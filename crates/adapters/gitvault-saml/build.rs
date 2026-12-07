//! Compiles the libxmlsec1 wrapper (`csrc/gv_xmlsec.c`) when the `xmlsec`
//! feature is on; does nothing otherwise.

fn main() {
    println!("cargo:rerun-if-changed=csrc/gv_xmlsec.c");
    #[cfg(feature = "xmlsec")]
    {
        let lib = pkg_config::Config::new()
            .atleast_version("1.2.30")
            .probe("xmlsec1-openssl")
            .expect("libxmlsec1 (OpenSSL backend) not found by pkg-config: install libxmlsec1-dev, libxml2-dev and pkg-config");
        let mut build = cc::Build::new();
        build.file("csrc/gv_xmlsec.c").warnings(true).extra_warnings(true);
        for dir in &lib.include_paths {
            build.include(dir);
        }
        for (name, value) in &lib.defines {
            build.define(name, value.as_deref());
        }
        build.compile("gv_xmlsec");
    }
}
