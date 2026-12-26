use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::sync::mpsc::{self, Sender};
use tokio::task::{JoinHandle, spawn_blocking};

use crate::domain::name::numbered;
use crate::domain::segments::Map;
use crate::domain::state::Error;
use crate::journal::{Journal, Phase, if_exists};
use crate::lock;

const QUEUE: usize = 64;

pub(crate) struct Block {
    pub index: usize,
    pub position: u64,
    pub data: Bytes,
}

/// Sobe a thread que escreve um download. Ela acaba quando a fila fecha e devolve o que deu errado.
/// Sem diário (fluxo único), só escreve: não há posição para retomar.
pub(crate) fn start(
    file: File,
    map: Arc<Mutex<Map>>,
    journal: Option<Journal>,
    interval: Duration,
) -> (Sender<Block>, JoinHandle<io::Result<()>>) {
    let (blocks, queue) = mpsc::channel(QUEUE);
    (blocks, spawn_blocking(move || write(file, queue, &map, journal, interval)))
}

fn write(
    mut file: File,
    mut queue: mpsc::Receiver<Block>,
    map: &Mutex<Map>,
    mut journal: Option<Journal>,
    interval: Duration,
) -> io::Result<()> {
    let mut saved_at = Instant::now();
    while let Some(Block { index, position, data }) = queue.blocking_recv() {
        file.seek(SeekFrom::Start(position))?;
        file.write_all(&data)?;
        let is_over = lock(map).written(index, position, data.len());
        if is_over || saved_at.elapsed() >= interval {
            record(&file, map, &mut journal)?;
            saved_at = Instant::now();
        }
    }
    record(&file, map, &mut journal)
}

/// Só esta thread avança o mapa, então a foto tirada aqui já está toda escrita. Ela vai para o
/// diário depois do `sync_data`: o diário nunca promete byte que o disco pode perder.
fn record(file: &File, map: &Mutex<Map>, journal: &mut Option<Journal>) -> io::Result<()> {
    let Some(journal) = journal else { return Ok(()) };
    if let Phase::DownloadingSegments { segments, .. } = &mut journal.phase {
        *segments = lock(map).spans();
    }
    file.sync_data()?;
    journal.save()
}

/// Reserva um nome livre e cria o `.fetchrush`. O diário vai antes, para uma morte entre os dois não
/// deixar um `.fetchrush` que ninguém conhece.
pub(crate) fn create(journal: &mut Journal, size: u64) -> io::Result<File> {
    fs::create_dir_all(&journal.folder)?;
    let others = journal.others()?;
    loop {
        let partial = journal.partial();
        if free(&journal.folder, &numbered(&journal.name, journal.number), &others) && !exists(&partial) {
            journal.save()?;
            match OpenOptions::new().write(true).create_new(true).open(partial) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                created => {
                    let file = created?;
                    #[cfg(windows)]
                    if size >= SPARSE_FROM {
                        make_sparse(&journal.partial());
                    }
                    file.set_len(size)?;
                    return Ok(file);
                }
            }
        }
        journal.number += 1;
    }
}

/// Abaixo disto, chamar o `fsutil` demora mais que preencher o arquivo.
#[cfg(windows)]
const SPARSE_FROM: u64 = 16 * 1024 * 1024;

/// No NTFS o arquivo não nasce esparso: o primeiro bloco do último trecho faria o sistema escrever zeros
/// em tudo que vem antes, com o download parado. Se não der, é só essa espera.
// ponytail: um processo por download, uns 20 ms. A chamada direta (`FSCTL_SET_SPARSE`) pede `unsafe`.
#[cfg(windows)]
fn make_sparse(path: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Some(system) = std::env::var_os("SystemRoot") else { return };
    let mut fsutil = Command::new(Path::new(&system).join("System32").join("fsutil.exe"));
    fsutil.args(["sparse", "setflag"]).arg(path).creation_flags(CREATE_NO_WINDOW);
    let _ = fsutil.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Abre o `.fetchrush` de uma retomada. `None` se ele não está lá com o tamanho certo.
pub(crate) fn reopen(journal: &Journal, size: u64) -> io::Result<Option<File>> {
    let Some(file) = if_exists(OpenOptions::new().write(true).open(journal.partial()))? else {
        return Ok(None);
    };
    Ok((file.metadata()?.len() == size).then_some(file))
}

/// Dá o nome final ao arquivo completo.
pub(crate) fn finalize(file: File, mut journal: Journal, size: u64) -> Result<PathBuf, Error> {
    if file.metadata()?.len() != size {
        return Err(Error::Internal("o arquivo completo não tem o tamanho esperado"));
    }
    file.sync_all()?;
    drop(file);
    Ok(publish(&mut journal, size)?)
}

/// Fecha um download que morreu ao finalizar. `None` se não sobrou nem o `.fetchrush` nem o nome final.
pub(crate) fn resume_finalization(mut journal: Journal, final_name: &str, size: u64) -> io::Result<Option<PathBuf>> {
    let has_size = |path: &Path| {
        let data = if_exists(fs::metadata(path))?;
        Ok::<_, io::Error>(data.is_some_and(|data| data.is_file() && data.len() == size))
    };
    let destination = journal.folder.join(final_name);
    if has_size(&destination)? {
        if_exists(fs::remove_file(journal.partial()))?;
        return Ok(Some(destination));
    }
    if has_size(&journal.partial())? {
        return publish(&mut journal, size).map(Some);
    }
    Ok(None)
}

fn publish(journal: &mut Journal, size: u64) -> io::Result<PathBuf> {
    let partial = journal.partial();
    let others = journal.others()?;
    let mut number = journal.number;
    loop {
        let final_name = numbered(&journal.name, number);
        let destination = journal.folder.join(&final_name);
        if free(&journal.folder, &final_name, &others) {
            journal.phase = Phase::Finishing { final_name, size };
            journal.save()?;
            match claim_name(&partial, &destination) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                result => {
                    result?;
                    if_exists(fs::remove_file(&partial))?;
                    return Ok(destination);
                }
            }
        }
        number += 1;
    }
}

/// O link falha se o nome já existe; o `rename` sobrescreveria o arquivo de outra pessoa.
fn claim_name(partial: &Path, destination: &Path) -> io::Result<()> {
    match fs::hard_link(partial, destination) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
            // ponytail: exFAT e FAT32 não têm link. Entre conferir e renomear sobra uma janela de
            // milésimos; fechá-la pede `renamex_np` e `renameat2`, um por sistema e com `unsafe`.
            if exists(destination) {
                return Err(ErrorKind::AlreadyExists.into());
            }
            fs::rename(partial, destination)
        }
        result => result,
    }
}

/// O disco sozinho não basta: o arquivo de outro download pode ter sido apagado, e o diário dele
/// tomaria pelo seu o que aparecesse ali com o mesmo tamanho.
fn free(folder: &Path, name: &str, others: &[Journal]) -> bool {
    !exists(&folder.join(name)) && !others.iter().any(|other| other.reservation(folder, name))
}

/// Link quebrado também ocupa o nome.
fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::segments::Span;
    use crate::domain::validator::Validator;

    #[test]
    fn journal_guarantees_only_what_was_written_and_not_what_the_network_delivered() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("1.json");
        let mut map = Map::in_segments(100, 1).unwrap();
        map.receive(0, 100);
        let phase = Phase::DownloadingSegments {
            total: 100,
            validator: Validator::Etag("\"v1\"".into()),
            segments: map.spans(),
        };
        let text = String::new;
        let journal = Journal::new(path.clone(), text(), text(), folder.path().into(), "x".into(), phase);
        let file = File::create(folder.path().join("x.fetchrush")).unwrap();
        let (blocks, queue) = mpsc::channel(1);
        blocks.try_send(Block { index: 0, position: 0, data: Bytes::from_static(&[1; 40]) }).ok().unwrap();
        drop(blocks);

        write(file, queue, &Mutex::new(map), Some(journal), Duration::ZERO).unwrap();

        let Phase::DownloadingSegments { segments, .. } = Journal::read(&path).unwrap().unwrap().phase else {
            panic!()
        };
        assert_eq!(segments, [Span { start: 0, position: 40, end: 100 }]);
    }

    #[cfg(windows)]
    #[test]
    fn large_partial_is_sparse_so_the_last_segment_does_not_wait_for_zeros() {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_SPARSE_FILE: u32 = 0x200;
        let folder = tempfile::tempdir().unwrap();
        let new = |name: &str| {
            let path = folder.path().join(format!("{name}.json"));
            Journal::new(
                path,
                String::new(),
                String::new(),
                folder.path().into(),
                name.into(),
                Phase::DownloadingStream,
            )
        };

        let [large, small] = [("grande com espaço.iso", SPARSE_FROM), ("pequeno", SPARSE_FROM - 1)]
            .map(|(name, size)| create(&mut new(name), size).unwrap().metadata().unwrap());

        assert_eq!((large.len(), small.len()), (SPARSE_FROM, SPARSE_FROM - 1));
        assert!(large.file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE != 0);
        assert!(small.file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE == 0);
    }

    #[test]
    fn name_claimed_by_another_journal_is_refused_even_without_the_file() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("destination");
        fs::create_dir(&destination).unwrap();
        let new = |id: &str, folder: PathBuf, name: &str, phase| {
            let path = root.path().join(format!("journals/{id}.json"));
            Journal::new(path, String::new(), String::new(), folder, name.into(), phase)
        };
        let finishing = |name: &str| Phase::Finishing { final_name: name.into(), size: 3 };
        let others = [
            // A mesma pasta escrita de outro jeito, e um nome que no macOS e no Windows é o mesmo.
            new("1", destination.join("../destination"), "Disco.IMG", Phase::DownloadingStream),
            // Achou `disk.img` ocupado ao publicar e morreu antes de criar o nome final.
            new("2", destination.clone(), "outro.img", finishing("disco (1).img")),
            new("3", root.path().join("outra pasta"), "disco (2).img", Phase::DownloadingStream),
        ];
        others.iter().for_each(|other| other.save().unwrap());

        let mut journal = new("4", destination.clone(), "disco.img", Phase::DownloadingStream);
        let mut file = create(&mut journal, 0).unwrap();
        file.write_all(b"meu").unwrap();
        new("5", destination.clone(), "disco (3).img", Phase::DownloadingStream).save().unwrap();
        fs::write(destination.join("disco (2).img"), "chegou depois").unwrap();
        let path = finalize(file, journal.clone(), 3).unwrap();

        assert_eq!(journal.partial(), destination.join("disco (2).img.fetchrush"));
        assert_eq!(path, destination.join("disco (4).img"));
        assert_eq!(fs::read(path).unwrap(), b"meu");
    }

    #[test]
    fn final_name_taken_at_the_last_moment_is_not_overwritten() {
        let folder = tempfile::tempdir().unwrap();
        let (partial, destination) = (folder.path().join("nome.ext.fetchrush"), folder.path().join("nome.ext"));
        fs::write(&partial, "baixado").unwrap();
        fs::write(&destination, "de outra pessoa").unwrap();

        let result = claim_name(&partial, &destination);

        assert_eq!(result.unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&destination).unwrap(), b"de outra pessoa");
        assert_eq!(fs::read(&partial).unwrap(), b"baixado");
    }
}
