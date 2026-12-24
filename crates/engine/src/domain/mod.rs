//! Regras puras: sem rede, disco nem relógio.

pub mod limit;
pub mod name;
pub mod schedule;
pub mod segments;
pub mod state;
pub mod validator;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    #[test]
    fn domain_knows_no_network_disk_or_clock() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/domain");
        let files = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
        let mut checked = 0;
        for path in files.filter(|path| path.file_name().is_some_and(|name| name != "mod.rs")) {
            let text = fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap();
            for forbidden in ["tokio", "reqwest", "fs::", "std::net", "::now("] {
                assert!(!code.contains(forbidden), "{} usa {forbidden}", path.display());
            }
            checked += 1;
        }
        assert!(checked >= 5);
    }
}
