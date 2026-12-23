use std::sync::Arc;

use sha2::{Digest, Sha256};

/// Números sorteados que se repetem com a mesma semente (SplitMix64).
pub struct Sorteio(pub u64);

impl Sorteio {
    pub fn proximo(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut valor = self.0;
        valor = (valor ^ (valor >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        valor = (valor ^ (valor >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        valor ^ (valor >> 31)
    }
}

/// Conteúdo de um arquivo de teste. Não se repete dentro do arquivo: trecho fora do lugar muda o SHA.
pub fn gerar(semente: u64, tamanho: usize) -> Arc<[u8]> {
    let mut sorteio = Sorteio(semente);
    let mut bytes = Vec::with_capacity(tamanho + 8);
    while bytes.len() < tamanho {
        bytes.extend_from_slice(&sorteio.proximo().to_le_bytes());
    }
    bytes.truncate(tamanho);
    bytes.into()
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
