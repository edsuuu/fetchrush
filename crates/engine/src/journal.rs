use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::domain::name::numbered;
use crate::domain::segments::Span;
use crate::domain::state::Warning;
use crate::domain::validator::Validator;

/// Quem lê os diários dos outros não pode pegar um deles no meio da troca: no Windows, por um
/// instante, ele aparece como proibido ou ausente. Basta valer neste processo, o único na pasta.
static SWAP: RwLock<()> = RwLock::new(());

/// O que permite continuar um download depois que o processo morre. Nunca diz mais do que o
/// disco tem: quem grava sincroniza o arquivo antes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    #[serde(skip)]
    path: PathBuf,
    /// Endereço que a pessoa pediu.
    pub url: String,
    /// Endereço que respondeu à sonda e para onde vão os outros pedidos.
    pub final_url: String,
    pub folder: PathBuf,
    pub name: String,
    /// Distingue `name.ext`, `name (1).ext`...
    pub number: u32,
    pub warnings: Vec<Warning>,
    pub phase: Phase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    DownloadingSegments { total: u64, validator: Validator, segments: Vec<Span> },
    DownloadingStream,
    Finishing { final_name: String, size: u64 },
}

impl Journal {
    pub fn new(path: PathBuf, url: String, final_url: String, folder: PathBuf, name: String, phase: Phase) -> Self {
        Self { path, url, final_url, folder, name, number: 0, warnings: Vec::new(), phase }
    }

    /// `None` se não existe ou não dá para entender: nos dois casos o download recomeça.
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        let text = {
            let _still = SWAP.read().unwrap_or_else(PoisonError::into_inner);
            if_exists(fs::read(path))?
        };
        let journal = text.and_then(|text| serde_json::from_slice::<Self>(&text).ok());
        Ok(journal.map(|journal| Self { path: path.to_owned(), ..journal }))
    }

    /// Troca o arquivo inteiro de uma vez: quem lê vê o diário antigo ou o novo, nunca metade.
    pub fn save(&self) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = self.path.with_extension("tmp");
        let mut file = File::create(&temporary)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        drop(file);
        let _alone = SWAP.write().unwrap_or_else(PoisonError::into_inner);
        fs::rename(temporary, &self.path)
    }

    /// O diário deste endereço nesta pasta, para rodar de novo continuar. Se não há, um caminho livre.
    pub fn locate(data_folder: &Path, url: &Url, destination: &Path) -> io::Result<PathBuf> {
        let journals = data_folder.join("journals");
        fs::create_dir_all(&journals)?;
        let own = |journal: &Self| journal.url == url.as_str() && journal.folder == destination;
        if let Some(journal) = Self::all(&journals)?.into_iter().find(own) {
            return Ok(journal.path);
        }
        let mut number = 1;
        loop {
            let path = journals.join(format!("{number}.json"));
            if !path.try_exists()? {
                return Ok(path);
            }
            number += 1;
        }
    }

    fn all(journals: &Path) -> io::Result<Vec<Self>> {
        let mut all = Vec::new();
        for entry in fs::read_dir(journals)? {
            let path = entry?.path();
            if path.extension().is_some_and(|end| end == "json") {
                all.extend(Self::read(&path)?);
            }
        }
        Ok(all)
    }

    /// Os dos outros downloads, guardados ao lado deste.
    pub(crate) fn others(&self) -> io::Result<Vec<Self>> {
        let Some(journals) = self.path.parent() else { return Ok(Vec::new()) };
        let mut others = if_exists(Self::all(journals))?.unwrap_or_default();
        others.retain(|other| other.path != self.path);
        Ok(others)
    }

    /// Se este download conta com o nome naquela pasta, esteja ou não o arquivo lá.
    pub(crate) fn reservation(&self, folder: &Path, name: &str) -> bool {
        // ponytail: no macOS e no Windows `A` e `a` são o mesmo arquivo; no Linux, isto só pula um
        // número à toa. "é" em um ou em dois caracteres não é comparado: pede tabela do Unicode.
        let same = |own: &str| own.to_lowercase() == name.to_lowercase();
        let when_finishing = matches!(&self.phase, Phase::Finishing { final_name, .. } if same(final_name));
        (when_finishing || same(&numbered(&self.name, self.number))) && same_folder(&self.folder, folder)
    }

    pub fn delete(path: &Path) -> io::Result<()> {
        let _alone = SWAP.write().unwrap_or_else(PoisonError::into_inner);
        if_exists(fs::remove_file(path)).map(drop)
    }

    pub fn partial(&self) -> PathBuf {
        self.folder.join(format!("{}.fetchrush", numbered(&self.name, self.number)))
    }

    /// Num disco desligado todo arquivo parece ausente. Só com a pasta no ar a falta do `.fetchrush` quer
    /// dizer que ele foi apagado.
    pub(crate) fn check_folder(&self) -> io::Result<()> {
        fs::metadata(&self.folder).map(drop).map_err(|error| {
            let folder = self.folder.display();
            let text = format!(
                "a pasta {folder} não está acessível ({error}); reconecte o disco ou, se ela foi apagada, recrie"
            );
            io::Error::new(error.kind(), text)
        })
    }

    /// Joga fora o que foi baixado. O diário sai por último: enquanto existe, alguém sabe do `.fetchrush`.
    pub(crate) fn discard(&self) -> io::Result<()> {
        if_exists(fs::remove_file(self.partial()))?;
        self.check_folder()?;
        Self::delete(&self.path)
    }
}

/// A mesma pasta pode ter sido pedida por um atalho ou com `..` no caminho.
fn same_folder(one: &Path, other: &Path) -> bool {
    one == other || matches!((fs::canonicalize(one), fs::canonicalize(other)), (Ok(one), Ok(other)) if one == other)
}

/// `None` só quando o sistema diz que o arquivo não existe. Outro erro não prova que ele sumiu.
pub(crate) fn if_exists<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use super::*;

    #[test]
    fn discarding_with_the_folder_unavailable_keeps_the_journal() {
        let root = tempfile::tempdir().unwrap();
        let (path, folder) = (root.path().join("1.json"), root.path().join("disco"));
        let text = String::new;
        let journal = Journal::new(path.clone(), text(), text(), folder.clone(), "x".into(), Phase::DownloadingStream);
        journal.save().unwrap();

        let unavailable = journal.discard();

        assert_eq!(unavailable.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(path.exists());
        fs::create_dir(folder).unwrap();
        journal.discard().unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn journal_being_replaced_is_always_readable_by_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("1.json");
        let text = String::new;
        let journal =
            Journal::new(path.clone(), text(), text(), folder.path().into(), "x".into(), Phase::DownloadingStream);
        journal.save().unwrap();
        let is_over = AtomicBool::new(false);

        thread::scope(|scope| {
            let readers = [(); 4].map(|()| {
                scope.spawn(|| {
                    while !is_over.load(Ordering::SeqCst) {
                        assert!(Journal::read(&path)?.is_some(), "o diário nunca falta nem aparece pela metade");
                    }
                    Ok::<_, io::Error>(())
                })
            });
            let saved = (0..1000).try_for_each(|_| journal.save());
            is_over.store(true, Ordering::SeqCst);

            saved.unwrap();
            readers.into_iter().for_each(|reader| reader.join().unwrap().unwrap());
        });
    }
}
