//! Regras puras: sem rede, disco nem relógio.

pub mod agenda;
pub mod estado;
pub mod limite;
pub mod nome;
pub mod trechos;
pub mod validador;

#[cfg(test)]
mod testes {
    use std::fs;
    use std::path::Path;

    #[test]
    fn dominio_nao_conhece_rede_disco_nem_relogio() {
        let pasta = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/dominio");
        let arquivos = fs::read_dir(pasta).unwrap().map(|entrada| entrada.unwrap().path());
        let mut conferidos = 0;
        for caminho in arquivos.filter(|caminho| caminho.file_name().is_some_and(|nome| nome != "mod.rs")) {
            let texto = fs::read_to_string(&caminho).unwrap();
            let codigo = texto.split("#[cfg(test)]").next().unwrap();
            for proibido in ["tokio", "reqwest", "fs::", "std::net", "::now("] {
                assert!(!codigo.contains(proibido), "{} usa {proibido}", caminho.display());
            }
            conferidos += 1;
        }
        assert!(conferidos >= 5);
    }
}
