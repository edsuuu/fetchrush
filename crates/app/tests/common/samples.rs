//! Downloads montados à mão, para os testes de dentro e de fora da crate.

use fetchrush_engine::domain::state::{Download, MAIN_QUEUE, Status};

pub fn download(id: u64, name: &str, status: Status) -> Download {
    Download {
        id,
        url: format!("https://exemplo.org/{name}"),
        folder: None,
        destination: None,
        name: Some(name.to_owned()),
        queue: Some(MAIN_QUEUE.to_owned()),
        status,
        failure: None,
        total: None,
        downloaded: 0,
        segments: Vec::new(),
        resumes: None,
        warnings: Vec::new(),
        connections: None,
        expected_size: None,
        ca: None,
    }
}
