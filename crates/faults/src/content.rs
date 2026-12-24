use std::sync::Arc;

use sha2::{Digest, Sha256};

/// Números sorteados que se repetem com a mesma semente (SplitMix64).
pub struct Lottery(pub u64);

impl Lottery {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }
}

/// Conteúdo de um arquivo de teste. Não se repete dentro do arquivo: trecho fora do lugar muda o SHA.
pub fn generate(seed: u64, size: usize) -> Arc<[u8]> {
    let mut lottery = Lottery(seed);
    let mut bytes = Vec::with_capacity(size + 8);
    while bytes.len() < size {
        bytes.extend_from_slice(&lottery.next_u64().to_le_bytes());
    }
    bytes.truncate(size);
    bytes.into()
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}
