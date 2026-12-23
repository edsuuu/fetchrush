use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::sync::mpsc::{self, Sender};
use tokio::task::{JoinHandle, spawn_blocking};

use crate::diario::{Diario, Fase, se_existe};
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
    (blocos, spawn_blocking(move || escrever(arquivo, fila, &mapa, diario, intervalo)))
}

fn escrever(
    mut arquivo: File,
    mut fila: mpsc::Receiver<Bloco>,
    mapa: &Mutex<Mapa>,
    mut diario: Option<Diario>,
    intervalo: Duration,
) -> io::Result<()> {
    let mut gravado = Instant::now();
    while let Some(Bloco { indice, posicao, dados }) = fila.blocking_recv() {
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
    let outros = diario.outros()?;
    loop {
        let parcial = diario.parcial();
        if livre(&diario.pasta, &numerado(&diario.nome, diario.numero), &outros) && !existe(&parcial) {
            diario.gravar()?;
            match OpenOptions::new().write(true).create_new(true).open(parcial) {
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
pub(crate) fn reabrir(diario: &Diario, tamanho: u64) -> io::Result<Option<File>> {
    let Some(arquivo) = se_existe(OpenOptions::new().write(true).open(diario.parcial()))? else {
        return Ok(None);
    };
    Ok((arquivo.metadata()?.len() == tamanho).then_some(arquivo))
}

/// Dá o nome final ao arquivo completo.
pub(crate) fn finalizar(arquivo: File, mut diario: Diario, tamanho: u64) -> Result<PathBuf, Erro> {
    if arquivo.metadata()?.len() != tamanho {
        return Err(Erro::Interno("o arquivo completo não tem o tamanho esperado"));
    }
    arquivo.sync_all()?;
    drop(arquivo);
    Ok(publicar(&mut diario, tamanho)?)
}

/// Fecha um download que morreu ao finalizar. `None` se não sobrou nem o `.puxa` nem o nome final.
pub(crate) fn retomar_finalizacao(mut diario: Diario, nome_final: &str, tamanho: u64) -> io::Result<Option<PathBuf>> {
    let tem_tamanho = |caminho: &Path| {
        let dados = se_existe(fs::metadata(caminho))?;
        Ok::<_, io::Error>(dados.is_some_and(|dados| dados.is_file() && dados.len() == tamanho))
    };
    let destino = diario.pasta.join(nome_final);
    if tem_tamanho(&destino)? {
        se_existe(fs::remove_file(diario.parcial()))?;
        return Ok(Some(destino));
    }
    if tem_tamanho(&diario.parcial())? {
        return publicar(&mut diario, tamanho).map(Some);
    }
    Ok(None)
}

fn publicar(diario: &mut Diario, tamanho: u64) -> io::Result<PathBuf> {
    let parcial = diario.parcial();
    let outros = diario.outros()?;
    let mut numero = diario.numero;
    loop {
        let nome_final = numerado(&diario.nome, numero);
        let destino = diario.pasta.join(&nome_final);
        if livre(&diario.pasta, &nome_final, &outros) {
            diario.fase = Fase::Finalizando { nome_final, tamanho };
            diario.gravar()?;
            match nomear(&parcial, &destino) {
                Err(erro) if erro.kind() == ErrorKind::AlreadyExists => {}
                resultado => {
                    resultado?;
                    se_existe(fs::remove_file(&parcial))?;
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

/// O disco sozinho não basta: o arquivo de outro download pode ter sido apagado, e o diário dele
/// tomaria pelo seu o que aparecesse ali com o mesmo tamanho.
fn livre(pasta: &Path, nome: &str, outros: &[Diario]) -> bool {
    !existe(&pasta.join(nome)) && !outros.iter().any(|outro| outro.reserva(pasta, nome))
}

/// Link quebrado também ocupa o nome.
fn existe(caminho: &Path) -> bool {
    fs::symlink_metadata(caminho).is_ok()
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::dominio::trechos::Faixa;
    use crate::dominio::validador::Validador;

    #[test]
    fn diario_garante_so_o_que_foi_escrito_e_nao_o_que_a_rede_entregou() {
        let pasta = tempfile::tempdir().unwrap();
        let caminho = pasta.path().join("1.json");
        let mut mapa = Mapa::em_trechos(100, 1).unwrap();
        mapa.receber(0, 100);
        let fase =
            Fase::BaixandoTrechos { total: 100, validador: Validador::Etag("\"v1\"".into()), trechos: mapa.faixas() };
        let texto = String::new;
        let diario = Diario::novo(caminho.clone(), texto(), texto(), pasta.path().into(), "x".into(), fase);
        let arquivo = File::create(pasta.path().join("x.puxa")).unwrap();
        let (blocos, fila) = mpsc::channel(1);
        blocos.try_send(Bloco { indice: 0, posicao: 0, dados: Bytes::from_static(&[1; 40]) }).ok().unwrap();
        drop(blocos);

        escrever(arquivo, fila, &Mutex::new(mapa), Some(diario), Duration::ZERO).unwrap();

        let Fase::BaixandoTrechos { trechos, .. } = Diario::ler(&caminho).unwrap().unwrap().fase else { panic!() };
        assert_eq!(trechos, [Faixa { inicio: 0, posicao: 40, fim: 100 }]);
    }

    #[test]
    fn nome_que_outro_diario_conta_como_seu_nao_serve_nem_sem_o_arquivo_la() {
        let raiz = tempfile::tempdir().unwrap();
        let destino = raiz.path().join("destino");
        fs::create_dir(&destino).unwrap();
        let novo = |id: &str, pasta: PathBuf, nome: &str, fase| {
            let caminho = raiz.path().join(format!("diarios/{id}.json"));
            Diario::novo(caminho, String::new(), String::new(), pasta, nome.into(), fase)
        };
        let finalizando = |nome: &str| Fase::Finalizando { nome_final: nome.into(), tamanho: 3 };
        let outros = [
            // A mesma pasta escrita de outro jeito, e um nome que no macOS e no Windows é o mesmo.
            novo("1", destino.join("../destino"), "Disco.IMG", Fase::BaixandoFluxoUnico),
            // Achou `disco.img` ocupado ao publicar e morreu antes de criar o nome final.
            novo("2", destino.clone(), "outro.img", finalizando("disco (1).img")),
            novo("3", raiz.path().join("outra pasta"), "disco (2).img", Fase::BaixandoFluxoUnico),
        ];
        outros.iter().for_each(|outro| outro.gravar().unwrap());

        let mut diario = novo("4", destino.clone(), "disco.img", Fase::BaixandoFluxoUnico);
        let mut arquivo = criar(&mut diario, 0).unwrap();
        arquivo.write_all(b"meu").unwrap();
        novo("5", destino.clone(), "disco (3).img", Fase::BaixandoFluxoUnico).gravar().unwrap();
        fs::write(destino.join("disco (2).img"), "chegou depois").unwrap();
        let caminho = finalizar(arquivo, diario.clone(), 3).unwrap();

        assert_eq!(diario.parcial(), destino.join("disco (2).img.puxa"));
        assert_eq!(caminho, destino.join("disco (4).img"));
        assert_eq!(fs::read(caminho).unwrap(), b"meu");
    }

    #[test]
    fn nome_final_ocupado_no_ultimo_instante_nao_e_sobrescrito() {
        let pasta = tempfile::tempdir().unwrap();
        let (parcial, destino) = (pasta.path().join("nome.ext.puxa"), pasta.path().join("nome.ext"));
        fs::write(&parcial, "baixado").unwrap();
        fs::write(&destino, "de outra pessoa").unwrap();

        let resultado = nomear(&parcial, &destino);

        assert_eq!(resultado.unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&destino).unwrap(), b"de outra pessoa");
        assert_eq!(fs::read(&parcial).unwrap(), b"baixado");
    }
}
