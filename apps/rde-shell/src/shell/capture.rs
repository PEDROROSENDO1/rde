//! Componente do shell: captura de tela e gravação de vídeo.
//!
//! A UI nunca bloqueia: as ações de captura/gravação lançam comandos
//! assíncronos (`Task::perform`) que executam `grim`/`slurp`/`ffmpeg`/portal
//! fora da thread de renderização e devolvem `ScreenshotFinished`/
//! `RecordingToggled`. O estado de gravação é relido do arquivo em
//! `$XDG_RUNTIME_DIR/rde` quando o watcher (`recording_watch`) detecta mudança,
//! então gravações iniciadas pelo atalho global do Pila também aparecem na
//! hora no indicador; enquanto há gravação ativa, um tick lento cobre
//! processos encerrados sem evento.

use super::*;
use crate::system::windows::WindowInfo;
use crate::ui::CaptureDialogMode;
use rde_platform::capture::{self, ScreenshotTarget, feedback};
use rde_platform::recording::{self, ToggleOutcome};
use std::time::Duration as StdDuration;

#[derive(Debug, Clone, Default)]
pub struct CaptureState {
    pub screenshot_pending: bool,
    pub record_pending: bool,
    pub recording: bool,
    pub recording_starting: bool,
    /// Aba ativa do diálogo de captura (captura de tela ou gravação).
    pub dialog_mode: CaptureDialogMode,
    /// Janelas do compositor exibidas no diálogo de captura de janela.
    pub windows: Vec<WindowInfo>,
    pub windows_loading: bool,
    /// A última consulta de janelas falhou (Pila indisponível).
    pub windows_failed: bool,
}

impl CaptureState {
    /// Estado inicial lido do processo de gravação (se houver).
    pub fn bootstrap() -> Self {
        let mut state = Self::default();
        state.refresh();
        state
    }

    pub fn refresh(&mut self) {
        let status = recording::status();
        self.recording = status.active;
        self.recording_starting = status.starting;
    }

    pub fn begin_windows_load(&mut self) {
        self.windows.clear();
        self.windows_loading = true;
        self.windows_failed = false;
    }

    pub fn finish_windows_load(&mut self, windows: Option<Vec<WindowInfo>>) {
        self.windows_failed = windows.is_none();
        self.windows = windows.unwrap_or_default();
        self.windows_loading = false;
    }
}

/// Executa uma tarefa bloqueante (captura/portal/espera de parada) em uma
/// thread própria e devolve o resultado ao runtime do iced sem travar a UI.
async fn run_blocking(
    task: impl FnOnce() -> Result<String, String> + Send + 'static,
) -> Result<String, String> {
    let (sender, receiver) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(task());
    });
    match receiver.await {
        Ok(result) => result,
        Err(_) => Err("tarefa de captura interrompida".to_string()),
    }
}

fn notify_error_async(summary: &'static str, body: String) {
    std::thread::spawn(move || feedback(summary, &body));
}

/// Consulta `pila msg --json windows` fora da thread da UI (com timeout) para
/// preencher a lista de janelas do diálogo de captura.
pub(super) fn windows_task() -> Task<Message> {
    Task::perform(
        async {
            let (sender, receiver) = futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                let _ = sender.send(crate::system::windows::list());
            });
            receiver.await.unwrap_or(None)
        },
        Message::CaptureWindowsLoaded,
    )
}

fn recording_outcome_text(outcome: ToggleOutcome) -> String {
    match outcome {
        ToggleOutcome::Started { pid } => format!("gravação iniciada (pid {pid})"),
        ToggleOutcome::Stopped { path } => path
            .map(|path| format!("gravação parada: {}", path.display()))
            .unwrap_or_else(|| "gravação parada".to_string()),
    }
}

impl Shell {
    /// Fecha overlays (para a UI não aparecer no PNG) e captura o alvo em
    /// segundo plano após um pequeno atraso para o compositor desmapear a
    /// superfície do painel/diálogo.
    fn launch_screenshot(&mut self, target: ScreenshotTarget) -> Task<Message> {
        if self.capture.screenshot_pending {
            return Task::none();
        }
        self.capture.screenshot_pending = true;
        self.overlays.close();
        Task::perform(
            run_blocking(move || {
                std::thread::sleep(StdDuration::from_millis(120));
                capture::take_screenshot_target(target)
                    .map(|saved| saved.path.display().to_string())
            }),
            Message::ScreenshotFinished,
        )
    }

    pub(super) fn handle_capture(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TakeScreenshot => {
                return self.launch_screenshot(ScreenshotTarget::Screen);
            }
            Message::TakeScreenshotRegion => {
                return self.launch_screenshot(ScreenshotTarget::Region);
            }
            Message::TakeScreenshotWindow(id) => {
                return self.launch_screenshot(ScreenshotTarget::Window(id));
            }
            Message::ScreenshotFinished(result) => {
                self.capture.screenshot_pending = false;
                match result {
                    Ok(path) => tracing::info!(%path, "captura de tela salva"),
                    Err(err) if capture::is_cancelled(&err) => {
                        tracing::info!("captura de tela cancelada");
                    }
                    Err(err) => {
                        tracing::warn!(%err, "falha na captura de tela");
                        notify_error_async("Falha na captura de tela", err);
                    }
                }
            }
            Message::CaptureDialogModeChanged(mode) => {
                self.capture.dialog_mode = mode;
            }
            Message::RefreshCaptureWindows => {
                self.capture.begin_windows_load();
                return windows_task();
            }
            Message::CaptureWindowsLoaded(windows) => {
                self.capture.finish_windows_load(windows);
            }
            Message::ToggleRecording => {
                if self.capture.record_pending {
                    return Task::none();
                }
                self.capture.record_pending = true;
                self.overlays.close();
                return Task::perform(
                    run_blocking(|| recording::toggle_recording().map(recording_outcome_text)),
                    Message::RecordingToggled,
                );
            }
            Message::StartRecordingSource(source) => {
                if self.capture.record_pending {
                    return Task::none();
                }
                self.capture.record_pending = true;
                self.overlays.close();
                return Task::perform(
                    run_blocking(move || {
                        std::thread::sleep(StdDuration::from_millis(120));
                        recording::start_recording_with_source(source).map(recording_outcome_text)
                    }),
                    Message::RecordingToggled,
                );
            }
            Message::RecordingToggled(result) => {
                self.capture.record_pending = false;
                match result {
                    Ok(info) => tracing::info!(%info, "toggle de gravação"),
                    Err(err) => {
                        tracing::warn!(%err, "falha no toggle de gravação");
                        notify_error_async("Falha na gravação de tela", err);
                    }
                }
                self.capture.refresh();
            }
            Message::CaptureStatusTick => {
                self.capture.refresh();
            }
            _ => {}
        }
        Task::none()
    }
}
