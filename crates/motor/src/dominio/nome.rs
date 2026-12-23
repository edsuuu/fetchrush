use std::path::Path;

use percent_encoding::percent_decode_str;

/// Cabe em qualquer sistema de arquivos mesmo com ` (999)` e `.puxa` no fim.
const TETO_EM_BYTES: usize = 200;

/// Nome de arquivo tirado do fim do endereço, reduzido a um componente só.
pub fn da_url(caminho: &str) -> String {
    let ultimo = caminho.rsplit('/').next().unwrap_or_default();
    seguro(&percent_decode_str(ultimo).decode_utf8_lossy())
}

/// Nada que venha da rede sai da pasta escolhida: separador vira `_`, e nome que o sistema
/// entende como outra coisa (`..`, vazio) vira `download`.
fn seguro(nome: &str) -> String {
    let mut limpo: String = nome
        .chars()
        .map(|letra| {
            if letra.is_control() || r#"/\:*?"<>|"#.contains(letra) {
                '_'
            } else {
                letra
            }
        })
        .collect();
    limpo.truncate(limpo.floor_char_boundary(TETO_EM_BYTES));
    let limpo = limpo
        .trim_start()
        .trim_end_matches(|letra: char| letra == '.' || letra.is_whitespace());
    if limpo.is_empty() {
        "download".to_owned()
    } else {
        limpo.to_owned()
    }
}

/// `nome.ext`, `nome (1).ext`, `nome (2).ext`...
pub fn numerado(nome: &str, numero: u32) -> String {
    if numero == 0 {
        return nome.to_owned();
    }
    let caminho = Path::new(nome);
    match (
        caminho.file_stem().and_then(|raiz| raiz.to_str()),
        caminho.extension().and_then(|fim| fim.to_str()),
    ) {
        (Some(raiz), Some(extensao)) => format!("{raiz} ({numero}).{extensao}"),
        _ => format!("{nome} ({numero})"),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nome_da_url_e_sempre_um_componente_so() {
        assert_eq!(
            da_url("/pasta/big%20buck%20bunny.mp4"),
            "big buck bunny.mp4"
        );
        assert_eq!(da_url("/x/..%2F..%2Fetc%2Fpasswd"), ".._.._etc_passwd");
        assert_eq!(da_url("/x/C%3A%5Cx"), "C__x");
        for vazio in ["/", "/x/", "/x/..", "/x/%20.%20"] {
            assert_eq!(da_url(vazio), "download", "{vazio}");
        }
        let longo = da_url(&format!("/{}", "ã".repeat(300)));
        assert_eq!(longo.len(), 200);
    }

    #[test]
    fn numero_entra_antes_da_extensao() {
        assert_eq!(numerado("nome.ext", 0), "nome.ext");
        assert_eq!(numerado("nome.ext", 1), "nome (1).ext");
        assert_eq!(numerado("LEIAME", 2), "LEIAME (2)");
    }
}
