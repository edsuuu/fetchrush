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
    BaixandoTrechos {
        total: u64,
        validador: Validador,
        trechos: Vec<Faixa>,
    },
    BaixandoFluxoUnico,
    Finalizando {
        nome_final: String,
        tamanho: u64,
    },
}

impl Diario {
    pub fn novo(
        caminho: PathBuf,
        url: String,
        url_final: String,
        pasta: PathBuf,
        nome: String,
        fase: Fase,
    ) -> Self {
        Self {
            caminho,
            url,
            url_final,
            pasta,
            nome,
            numero: 0,
            avisos: Vec::new(),
            fase,
        }
    }

    /// `None` se não existe ou não dá para entender: nos dois casos o download recomeça.
    pub fn ler(caminho: &Path) -> Option<Self> {
        let diario: Self = serde_json::from_slice(&fs::read(caminho).ok()?).ok()?;
        Some(Self {
            caminho: caminho.to_owned(),
            ..diario
        })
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
        for entrada in fs::read_dir(&diarios)? {
            let caminho = entrada?.path();
            let deste = |diario: Self| diario.url == url.as_str() && diario.pasta == destino;
            if caminho.extension().is_some_and(|fim| fim == "json")
                && Self::ler(&caminho).is_some_and(deste)
            {
                return Ok(caminho);
            }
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

    pub fn apagar(caminho: &Path) -> io::Result<()> {
        ignorar_ausente(fs::remove_file(caminho))
    }

    pub fn parcial(&self) -> PathBuf {
        self.pasta
            .join(format!("{}.puxa", numerado(&self.nome, self.numero)))
    }

    /// Joga fora o que foi baixado. O diário sai por último: enquanto existe, alguém sabe do `.puxa`.
    pub(crate) fn descartar(&self) -> io::Result<()> {
        ignorar_ausente(fs::remove_file(self.parcial()))?;
        Self::apagar(&self.caminho)
    }
}

pub(crate) fn ignorar_ausente(resultado: io::Result<()>) -> io::Result<()> {
    resultado.or_else(|erro| {
        if erro.kind() == io::ErrorKind::NotFound {
            Ok(())
        } else {
            Err(erro)
        }
    })
}
