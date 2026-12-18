//! Fila de operações de arquivos em thread própria.
//!
//! Cópias/movimentos grandes (ex.: enviar arquivos para um pendrive) rodam
//! fora do executor do iced, serializados numa fila. A UI continua navegável e
//! pode enfileirar novos envios enquanto o atual progride; eventos de progresso
//! são enviados de forma limitada (throttle) para não inundar o loop do iced.

use crate::fs::{self, ClipboardOp, PasteProgress};
use iced::futures::channel::mpsc;
use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(60);

#[derive(Debug, Clone)]
pub struct OperationProgress {
    pub id: u64,
    pub current_name: String,
    pub done_items: usize,
    pub total_items: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone)]
pub enum OpEvent {
    Started {
        id: u64,
        dest: PathBuf,
        cut: bool,
        items: usize,
    },
    Progress(OperationProgress),
    Finished {
        id: u64,
        result: Result<Vec<PathBuf>, String>,
    },
}

struct Job {
    id: u64,
    op: ClipboardOp,
    dest_dir: PathBuf,
    items: usize,
}

#[derive(Clone, Debug)]
pub struct OpQueue {
    sender: std_mpsc::Sender<Job>,
}

impl OpQueue {
    /// Inicia a thread da fila. Ela vive enquanto o app existir (o canal fecha
    /// quando a aplicação encerra e a thread termina).
    pub fn start() -> (Self, mpsc::UnboundedReceiver<OpEvent>) {
        let (job_tx, job_rx) = std_mpsc::channel::<Job>();
        let (event_tx, event_rx) = mpsc::unbounded::<OpEvent>();
        std::thread::Builder::new()
            .name("rde-files-operations".to_string())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let _ = event_tx.unbounded_send(OpEvent::Started {
                        id: job.id,
                        dest: job.dest_dir.clone(),
                        cut: job.op.cut,
                        items: job.items,
                    });
                    let mut last_emit: Option<Instant> = None;
                    let result = fs::paste_into_with_progress(
                        &job.op,
                        &job.dest_dir,
                        &mut |progress: PasteProgress| {
                            let now = Instant::now();
                            let finished = progress.total_items > 0
                                && progress.done_items >= progress.total_items
                                && progress.done_bytes >= progress.total_bytes;
                            let due = last_emit
                                .is_none_or(|last| now.duration_since(last) >= PROGRESS_INTERVAL);
                            if due || finished {
                                last_emit = Some(now);
                                let _ =
                                    event_tx.unbounded_send(OpEvent::Progress(OperationProgress {
                                        id: job.id,
                                        current_name: progress.current_name.clone(),
                                        done_items: progress.done_items,
                                        total_items: progress.total_items,
                                        done_bytes: progress.done_bytes,
                                        total_bytes: progress.total_bytes,
                                    }));
                            }
                        },
                    );
                    let _ = event_tx.unbounded_send(OpEvent::Finished { id: job.id, result });
                }
            })
            .expect("não foi possível iniciar a thread de operações");

        (Self { sender: job_tx }, event_rx)
    }

    pub fn enqueue(
        &self,
        id: u64,
        op: ClipboardOp,
        dest_dir: PathBuf,
        items: usize,
    ) -> Result<(), String> {
        self.sender
            .send(Job {
                id,
                op,
                dest_dir,
                items,
            })
            .map_err(|_| "a fila de operações foi encerrada inesperadamente".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::futures::StreamExt as _;
    use std::fs;

    #[test]
    fn queues_multiple_jobs_and_reports_progress() {
        let root = tempfile::tempdir().unwrap();
        let src_dir = root.path().join("origem");
        let dest = root.path().join("destino");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dest).unwrap();
        let first = src_dir.join("a.bin");
        let second = src_dir.join("b.txt");
        fs::write(&first, vec![1u8; 1024 * 1024 + 5]).unwrap();
        fs::write(&second, b"segundo arquivo").unwrap();

        let (queue, mut events) = OpQueue::start();
        queue
            .enqueue(
                1,
                ClipboardOp {
                    paths: vec![first],
                    cut: false,
                },
                dest.clone(),
                1,
            )
            .unwrap();
        queue
            .enqueue(
                2,
                ClipboardOp {
                    paths: vec![second.clone()],
                    cut: true,
                },
                dest.clone(),
                1,
            )
            .unwrap();

        let mut started = 0;
        let mut finished = 0;
        let mut progress = 0;
        iced::futures::executor::block_on(async {
            while finished < 2 {
                let Some(event) = events.next().await else {
                    break;
                };
                match event {
                    OpEvent::Started { .. } => started += 1,
                    OpEvent::Progress(_) => progress += 1,
                    OpEvent::Finished { result, .. } => {
                        assert!(result.is_ok(), "operação falhou: {result:?}");
                        finished += 1;
                    }
                }
            }
        });
        assert_eq!(started, 2);
        assert_eq!(finished, 2);
        assert!(progress >= 2);
        assert!(dest.join("a.bin").is_file());
        assert!(dest.join("b.txt").is_file());
        assert!(!second.exists());
    }
}
