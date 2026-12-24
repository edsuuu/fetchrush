//! Downloads montados à mão, para os testes de dentro e de fora da crate.

use puxa_motor::dominio::estado::{Download, FILA_PRINCIPAL, Situacao};

pub fn download(id: u64, nome: &str, situacao: Situacao) -> Download {
    Download {
        id,
        url: format!("https://exemplo.org/{nome}"),
        pasta: None,
        destino: None,
        nome: Some(nome.to_owned()),
        fila: Some(FILA_PRINCIPAL.to_owned()),
        situacao,
        falha: None,
        total: None,
        baixados: 0,
        trechos: Vec::new(),
        retoma: None,
        avisos: Vec::new(),
        conexoes: None,
        tamanho_esperado: None,
        ca: None,
    }
}
