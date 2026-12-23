use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::dominio::estado::Aviso;
use crate::dominio::nome::numerado;
use crate::dominio::trechos::Faixa;
use crate::dominio::validador::Validador;

/// O que permite continuar um download depois que o processo morre. Nunca diz mais do que o
/// disco tem: quem grava sincroniza o arquivo antes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diario {
    #[serde(skip)]
    caminho: PathBuf,
    /// Endereço que a pessoa pediu.
    pub url: String,
    /// Endereço que respondeu à sonda e para onde vão os outros pedidos.
    pub url_final: String,
    pub pasta: PathBuf,
    pub nome: String,
    /// Distingue `nome.ext`, `nome (1).ext`...
    pub numero: u32,
    pub avisos: Vec<Aviso>,
    pub fase: Fase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fase {
    BaixandoTrechos { total: u64, validador: Validador, trechos: Vec<Faixa> },
    BaixandoFluxoUnico,
    Finalizando { nome_final: String, tamanho: u64 },
}

impl Diario {
    pub fn novo(caminho: PathBuf, url: String, url_final: String, pasta: PathBuf, nome: String, fase: Fase) -> Self {
        Self { caminho, url, url_final, pasta, nome, numero: 0, avisos: Vec::new(), fase }
    }

    /// `None` se não existe ou não dá para entender: nos dois casos o download recomeça.
    pub fn ler(caminho: &Path) -> io::Result<Option<Self>> {
        let texto = se_existe(fs::read(caminho))?;
        let diario = texto.and_then(|texto| serde_json::from_slice::<Self>(&texto).ok());
        Ok(diario.map(|diario| Self { caminho: caminho.to_owned(), ..diario }))
    }

    /// Troca o arquivo inteiro de uma vez: quem lê vê o diário antigo ou o novo, nunca metade.
    pub fn gravar(&self) -> io::Result<()> {
        if let Some(pasta) = self.caminho.parent() {
            fs::create_dir_all(pasta)?;
        }
        let provisorio = self.caminho.with_extension("tmp");
        let mut arquivo = File::create(&provisorio)?;
        arquivo.write_all(&serde_json::to_vec(self)?)?;
        arquivo.sync_all()?;
        fs::rename(provisorio, &self.caminho)
    }

    /// O diário deste endereço nesta pasta, para rodar de novo continuar. Se não há, um caminho livre.
    pub fn localizar(pasta_de_dados: &Path, url: &Url, destino: &Path) -> io::Result<PathBuf> {
        let diarios = pasta_de_dados.join("diarios");
        fs::create_dir_all(&diarios)?;
        let deste = |diario: &Self| diario.url == url.as_str() && diario.pasta == destino;
        if let Some(diario) = Self::todos(&diarios)?.into_iter().find(deste) {
            return Ok(diario.caminho);
        }
        let mut numero = 1;
        loop {
            let caminho = diarios.join(format!("{numero}.json"));
            if !caminho.try_exists()? {
                return Ok(caminho);
            }
            numero += 1;
        }
    }

    fn todos(diarios: &Path) -> io::Result<Vec<Self>> {
        let mut todos = Vec::new();
        for entrada in fs::read_dir(diarios)? {
            let caminho = entrada?.path();
            if caminho.extension().is_some_and(|fim| fim == "json") {
                todos.extend(Self::ler(&caminho)?);
            }
        }
        Ok(todos)
    }

    /// Os dos outros downloads, guardados ao lado deste.
    pub(crate) fn outros(&self) -> io::Result<Vec<Self>> {
        let Some(diarios) = self.caminho.parent() else { return Ok(Vec::new()) };
        let mut outros = se_existe(Self::todos(diarios))?.unwrap_or_default();
        outros.retain(|outro| outro.caminho != self.caminho);
        Ok(outros)
    }

    /// Se este download conta com o nome naquela pasta, esteja ou não o arquivo lá.
    pub(crate) fn reserva(&self, pasta: &Path, nome: &str) -> bool {
        // ponytail: no macOS e no Windows `A` e `a` são o mesmo arquivo; no Linux, isto só pula um
        // número à toa. "é" em um ou em dois caracteres não é comparado: pede tabela do Unicode.
        let igual = |meu: &str| meu.to_lowercase() == nome.to_lowercase();
        let ao_finalizar = matches!(&self.fase, Fase::Finalizando { nome_final, .. } if igual(nome_final));
        (ao_finalizar || igual(&numerado(&self.nome, self.numero))) && mesma_pasta(&self.pasta, pasta)
    }

    pub fn apagar(caminho: &Path) -> io::Result<()> {
        se_existe(fs::remove_file(caminho)).map(drop)
    }

    pub fn parcial(&self) -> PathBuf {
        self.pasta.join(format!("{}.puxa", numerado(&self.nome, self.numero)))
    }

    /// Num disco desligado todo arquivo parece ausente. Só com a pasta no ar a falta do `.puxa` quer
    /// dizer que ele foi apagado.
    pub(crate) fn conferir_pasta(&self) -> io::Result<()> {
        fs::metadata(&self.pasta).map(drop).map_err(|erro| {
            let pasta = self.pasta.display();
            let texto = format!(
                "a pasta {pasta} não está acessível ({erro}); reconecte o disco ou, se ela foi apagada, recrie"
            );
            io::Error::new(erro.kind(), texto)
        })
    }

    /// Joga fora o que foi baixado. O diário sai por último: enquanto existe, alguém sabe do `.puxa`.
    pub(crate) fn descartar(&self) -> io::Result<()> {
        se_existe(fs::remove_file(self.parcial()))?;
        self.conferir_pasta()?;
        Self::apagar(&self.caminho)
    }
}

/// A mesma pasta pode ter sido pedida por um atalho ou com `..` no caminho.
fn mesma_pasta(uma: &Path, outra: &Path) -> bool {
    uma == outra || matches!((fs::canonicalize(uma), fs::canonicalize(outra)), (Ok(uma), Ok(outra)) if uma == outra)
}

/// `None` só quando o sistema diz que o arquivo não existe. Outro erro não prova que ele sumiu.
pub(crate) fn se_existe<T>(resultado: io::Result<T>) -> io::Result<Option<T>> {
    match resultado {
        Err(erro) if erro.kind() == io::ErrorKind::NotFound => Ok(None),
        resultado => resultado.map(Some),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn descartar_com_a_pasta_fora_do_ar_mantem_o_diario() {
        let raiz = tempfile::tempdir().unwrap();
        let (caminho, pasta) = (raiz.path().join("1.json"), raiz.path().join("disco"));
        let texto = String::new;
        let diario =
            Diario::novo(caminho.clone(), texto(), texto(), pasta.clone(), "x".into(), Fase::BaixandoFluxoUnico);
        diario.gravar().unwrap();

        let fora_do_ar = diario.descartar();

        assert_eq!(fora_do_ar.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(caminho.exists());
        fs::create_dir(pasta).unwrap();
        diario.descartar().unwrap();
        assert!(!caminho.exists());
    }
}
