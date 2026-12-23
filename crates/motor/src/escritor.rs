use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::sync::mpsc::{self, Sender};
use tokio::task::{JoinHandle, spawn_blocking};

use crate::diario::{Diario, Fase, ignorar_ausente};
use crate::dominio::estado::Erro;
use crate::dominio::nome::numerado;
use crate::dominio::trechos::Mapa;
use crate::travar;

const FILA: usize = 64;

pub(crate) struct Bloco {
    pub indice: usize,
    pub posicao: u64,
    pub dados: Bytes,
}

/// Sobe a thread que escreve um download. Ela acaba quando a fila fecha e devolve o que deu errado.
/// Sem diário (fluxo único), só escreve: não há posição para retomar.
pub(crate) fn iniciar(
    arquivo: File,
    mapa: Arc<Mutex<Mapa>>,
    diario: Option<Diario>,
    intervalo: Duration,
) -> (Sender<Bloco>, JoinHandle<io::Result<()>>) {
    let (blocos, fila) = mpsc::channel(FILA);
    (
        blocos,
        spawn_blocking(move || escrever(arquivo, fila, &mapa, diario, intervalo)),
    )
}

fn escrever(
    mut arquivo: File,
    mut fila: mpsc::Receiver<Bloco>,
    mapa: &Mutex<Mapa>,
    mut diario: Option<Diario>,
    intervalo: Duration,
) -> io::Result<()> {
    let mut gravado = Instant::now();
    while let Some(Bloco {
        indice,
        posicao,
        dados,
    }) = fila.blocking_recv()
    {
        arquivo.seek(SeekFrom::Start(posicao))?;
        arquivo.write_all(&dados)?;
        let acabou = travar(mapa).escrito(indice, posicao, dados.len());
        if acabou || gravado.elapsed() >= intervalo {
            registrar(&arquivo, mapa, &mut diario)?;
            gravado = Instant::now();
        }
    }
    registrar(&arquivo, mapa, &mut diario)
}

/// Só esta thread avança o mapa, então a foto tirada aqui já está toda escrita. Ela vai para o
/// diário depois do `sync_data`: o diário nunca promete byte que o disco pode perder.
fn registrar(arquivo: &File, mapa: &Mutex<Mapa>, diario: &mut Option<Diario>) -> io::Result<()> {
    let Some(diario) = diario else { return Ok(()) };
    if let Fase::BaixandoTrechos { trechos, .. } = &mut diario.fase {
        *trechos = travar(mapa).faixas();
    }
    arquivo.sync_data()?;
    diario.gravar()
}

/// Reserva um nome livre e cria o `.puxa`. O diário vai antes, para uma morte entre os dois não
/// deixar um `.puxa` que ninguém conhece.
pub(crate) fn criar(diario: &mut Diario, tamanho: u64) -> io::Result<File> {
    fs::create_dir_all(&diario.pasta)?;
    loop {
        let parcial = diario.parcial();
        if !existe(&diario.pasta.join(numerado(&diario.nome, diario.numero))) && !existe(&parcial) {
            diario.gravar()?;
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(parcial)
            {
                Err(erro) if erro.kind() == ErrorKind::AlreadyExists => {}
                criado => {
                    let arquivo = criado?;
                    arquivo.set_len(tamanho)?;
                    return Ok(arquivo);
                }
            }
        }
        diario.numero += 1;
    }
}

/// Abre o `.puxa` de uma retomada. `None` se ele não está lá com o tamanho certo.
pub(crate) fn reabrir(diario: &Diario, tamanho: u64) -> Option<File> {
    let arquivo = OpenOptions::new().write(true).open(diario.parcial()).ok()?;
    (arquivo.metadata().ok()?.len() == tamanho).then_some(arquivo)
}

/// Dá o nome final ao arquivo completo.
pub(crate) fn finalizar(arquivo: File, mut diario: Diario, tamanho: u64) -> Result<PathBuf, Erro> {
    if arquivo.metadata()?.len() != tamanho {
        return Err(Erro::Interno(
            "o arquivo completo não tem o tamanho esperado",
        ));
    }
    arquivo.sync_all()?;
    drop(arquivo);
    Ok(publicar(&mut diario, tamanho)?)
}

/// Fecha um download que morreu ao finalizar. `None` se não sobrou nem o `.puxa` nem o nome final.
pub(crate) fn retomar_finalizacao(
    mut diario: Diario,
    nome_final: &str,
    tamanho: u64,
) -> io::Result<Option<PathBuf>> {
    let tem_tamanho = |caminho: &Path| {
        fs::metadata(caminho).is_ok_and(|dados| dados.is_file() && dados.len() == tamanho)
    };
    let destino = diario.pasta.join(nome_final);
    if tem_tamanho(&destino) {
        ignorar_ausente(fs::remove_file(diario.parcial()))?;
        return Ok(Some(destino));
    }
    if tem_tamanho(&diario.parcial()) {
        return publicar(&mut diario, tamanho).map(Some);
    }
    Ok(None)
}

fn publicar(diario: &mut Diario, tamanho: u64) -> io::Result<PathBuf> {
    let parcial = diario.parcial();
    let mut numero = diario.numero;
    loop {
        let nome_final = numerado(&diario.nome, numero);
        let destino = diario.pasta.join(&nome_final);
        if !existe(&destino) {
            diario.fase = Fase::Finalizando {
                nome_final,
                tamanho,
            };
            diario.gravar()?;
            match nomear(&parcial, &destino) {
                Err(erro) if erro.kind() == ErrorKind::AlreadyExists => {}
                resultado => {
                    resultado?;
                    ignorar_ausente(fs::remove_file(&parcial))?;
                    return Ok(destino);
                }
            }
        }
        numero += 1;
    }
}

/// O link falha se o nome já existe; o `rename` sobrescreveria o arquivo de outra pessoa.
fn nomear(parcial: &Path, destino: &Path) -> io::Result<()> {
    match fs::hard_link(parcial, destino) {
        Err(erro) if erro.kind() != ErrorKind::AlreadyExists => {
            // ponytail: exFAT e FAT32 não têm link. Entre conferir e renomear sobra uma janela de
            // milésimos; fechá-la pede `renamex_np` e `renameat2`, um por sistema e com `unsafe`.
            if existe(destino) {
                return Err(ErrorKind::AlreadyExists.into());
            }
            fs::rename(parcial, destino)
        }
        resultado => resultado,
    }
}

/// Link quebrado também ocupa o nome.
fn existe(caminho: &Path) -> bool {
    fs::symlink_metadata(caminho).is_ok()
}
