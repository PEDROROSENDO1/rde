//! Componente do shell: estado e comandos do AutoClick.
//!
//! O worker e o ponteiro virtual vivem em `rde_platform::autoclick`; aqui só
//! conectamos a configuração persistente, o overlay, o editor de script e as
//! preferências do painel. As preferências alteradas no popup são aplicadas na
//! hora ao worker e gravadas no `config.ron` (sem sobrescrever outras seções
//! alteradas pelo Settings).

use super::*;
use crate::ui::CaptureKind;
use iced::Point;
use iced::widget::text_editor;
use rde_core::{AutoClickConfig, AutoClickMode, SCRIPT_EXAMPLE, SCRIPT_MAX_CHARS};
use rde_platform::autoclick::{AutoClick, AutoClickSettings, AutoClickStatus};
use std::sync::Arc;
use std::time::Duration;

/// Espera antes de gravar o script enquanto o usuário digita.
pub const SCRIPT_SAVE_DEBOUNCE: Duration = Duration::from_millis(650);

pub struct AutoClickState {
    engine: AutoClick,
    pub script_editor: text_editor::Content,
    pub script_dirty: bool,
    pub script_save_at: Option<Instant>,
    pub delay_input: String,
    pub limit_input: String,
    pub capture: Option<CaptureKind>,
    pub capture_cursor: Option<Point>,
}

impl Default for AutoClickState {
    fn default() -> Self {
        Self::new(&AutoClickConfig::default())
    }
}

impl AutoClickState {
    pub fn new(config: &AutoClickConfig) -> Self {
        Self {
            engine: AutoClick::new(),
            script_editor: text_editor::Content::with_text(&config.script),
            script_dirty: false,
            script_save_at: None,
            delay_input: config.start_delay_secs.to_string(),
            limit_input: format_limit_input(config.click_limit),
            capture: None,
            capture_cursor: None,
        }
    }

    pub fn settings(
        config: &AutoClickConfig,
        screen_width: u32,
        screen_height: u32,
    ) -> AutoClickSettings {
        AutoClickSettings {
            mode: config.mode,
            interval_ms: config.interval_ms,
            jitter_ms: config.jitter_ms,
            button: config.button,
            clicks_per_cycle: config.clicks_per_cycle,
            start_delay_secs: config.start_delay_secs,
            click_limit: config.click_limit,
            script: config.script.clone(),
            screen_width,
            screen_height,
        }
        .sanitized()
    }

    pub fn status(&self) -> AutoClickStatus {
        self.engine.status()
    }

    pub fn is_active(&self) -> bool {
        self.engine.is_active()
    }

    pub fn is_capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub fn stop(&self) {
        self.engine.stop();
    }

    pub fn sync_script_from_config(&mut self, config: &AutoClickConfig) {
        if self.script_editor.text() != config.script {
            self.script_editor = text_editor::Content::with_text(&config.script);
            self.clear_script_dirty();
        }
        self.delay_input = config.start_delay_secs.to_string();
        self.limit_input = format_limit_input(config.click_limit);
    }

    pub fn mark_script_dirty(&mut self) {
        self.script_dirty = true;
        self.script_save_at = Some(Instant::now() + SCRIPT_SAVE_DEBOUNCE);
    }

    pub fn clear_script_dirty(&mut self) {
        self.script_dirty = false;
        self.script_save_at = None;
    }

    pub fn begin_capture(&mut self, kind: CaptureKind) {
        self.engine.stop();
        self.capture = Some(kind);
        self.capture_cursor = None;
    }

    pub fn cancel_capture(&mut self) {
        self.capture = None;
        self.capture_cursor = None;
    }
}

impl Shell {
    /// Dimensões lógicas do monitor focado (fallback para o primeiro output).
    pub(super) fn focused_output_size(&self) -> (u32, u32) {
        self.dock
            .last_outputs
            .iter()
            .find(|output| output.focused)
            .or_else(|| self.dock.last_outputs.first())
            .map(|output| (output.width.max(1) as u32, output.height.max(1) as u32))
            .unwrap_or((1920, 1080))
    }

    pub(super) fn autoclick_settings(&self) -> AutoClickSettings {
        let (width, height) = self.focused_output_size();
        AutoClickState::settings(&self.config.autoclick, width, height)
    }

    pub(super) fn sync_autoclick_worker(&self) {
        if self.autoclick.engine.is_active() {
            self.autoclick.engine.update(self.autoclick_settings());
        }
    }

    fn save_autoclick_script_if_dirty(&mut self) -> Option<Task<Message>> {
        if !self.autoclick.script_dirty {
            return None;
        }
        self.autoclick.clear_script_dirty();
        Some(self.save_config_async())
    }

    /// Handler do grupo `autoclick`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_autoclick(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleAutoClick => {
                let open = !self.overlays.autoclick_open();
                if open {
                    self.overlays.show(Overlay::AutoClick);
                    self.animations.start(Surface::AutoClick);
                } else {
                    self.autoclick.cancel_capture();
                    self.overlays.close();
                    if let Some(task) = self.save_autoclick_script_if_dirty() {
                        return task;
                    }
                }
                self.launcher.close();
            }
            Message::AutoClickStart => {
                self.autoclick.cancel_capture();
                let settings = self.autoclick_settings();
                self.autoclick.engine.start(settings);
                if let Some(task) = self.save_autoclick_script_if_dirty() {
                    return task;
                }
            }
            Message::AutoClickStop => {
                self.autoclick.engine.stop();
            }
            Message::AutoClickReset => {
                self.autoclick.engine.reset_counter();
            }
            Message::AutoClickTick => {}
            Message::AutoClickSetMode(mode) => {
                if self.config.autoclick.mode != mode {
                    self.autoclick.stop();
                    self.autoclick.cancel_capture();
                    self.config.autoclick.mode = mode;
                    self.autoclick.clear_script_dirty();
                    return self.save_config_async();
                }
            }
            Message::AutoClickScriptAction(action) => {
                self.autoclick.script_editor.perform(action);
                let mut text = self.autoclick.script_editor.text();
                if text.len() > SCRIPT_MAX_CHARS {
                    let mut end = SCRIPT_MAX_CHARS;
                    while !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    text.truncate(end);
                    self.autoclick.script_editor = text_editor::Content::with_text(&text);
                }
                if text != self.config.autoclick.script {
                    self.config.autoclick.script = text;
                    self.autoclick.mark_script_dirty();
                }
            }
            Message::AutoClickScriptExample => {
                if self.config.autoclick.mode == AutoClickMode::Script {
                    self.autoclick.script_editor = text_editor::Content::with_text(SCRIPT_EXAMPLE);
                    self.config.autoclick.script = SCRIPT_EXAMPLE.to_string();
                    self.autoclick.mark_script_dirty();
                }
            }
            Message::AutoClickScriptSaveTick => {
                if self.autoclick.script_dirty
                    && self
                        .autoclick
                        .script_save_at
                        .is_some_and(|at| Instant::now() >= at)
                {
                    self.autoclick.clear_script_dirty();
                    return self.save_config_async();
                }
            }
            Message::AutoClickCaptureStart(kind) => {
                if self.config.autoclick.mode == AutoClickMode::Script {
                    self.autoclick.begin_capture(kind);
                }
            }
            Message::AutoClickCapturePointer(point) => {
                if self.autoclick.is_capturing() {
                    self.autoclick.capture_cursor = Some(point);
                }
            }
            Message::AutoClickCaptureConfirm => {
                let Some(kind) = self.autoclick.capture else {
                    return Task::none();
                };
                let Some(point) = self.autoclick.capture_cursor else {
                    return Task::none();
                };
                let (width, height) = self.focused_output_size();
                let x = clamp_capture_coordinate(point.x, width);
                let y = clamp_capture_coordinate(point.y, height);
                let commands = match kind {
                    CaptureKind::Move => format!("move {x} {y}"),
                    CaptureKind::Click => format!(
                        "move {x} {y}\nclick {}",
                        self.config.autoclick.button.script_name()
                    ),
                };
                append_script_commands(&mut self.autoclick.script_editor, &commands);
                self.config.autoclick.script = self.autoclick.script_editor.text();
                self.autoclick.cancel_capture();
                self.autoclick.clear_script_dirty();
                return self.save_config_async();
            }
            Message::AutoClickCaptureCancel => {
                self.autoclick.cancel_capture();
            }
            Message::AutoClickSetInterval(interval_ms) => {
                self.config.autoclick.interval_ms = u32::from(interval_ms).clamp(10, 2_000);
                self.config.autoclick.normalize();
                self.sync_autoclick_worker();
            }
            Message::AutoClickSetJitter(jitter_ms) => {
                self.config.autoclick.jitter_ms = u32::from(jitter_ms).min(200);
                self.config.autoclick.normalize();
                self.sync_autoclick_worker();
            }
            Message::AutoClickSetButton(button) => {
                self.config.autoclick.button = button;
                self.sync_autoclick_worker();
                return self.save_config_async();
            }
            Message::AutoClickSetClicksPerCycle(clicks) => {
                self.config.autoclick.clicks_per_cycle = clicks.clamp(1, 3);
                self.sync_autoclick_worker();
                return self.save_config_async();
            }
            Message::AutoClickSetStartDelay(secs) => {
                let secs = u32::from(secs).min(86_400);
                self.config.autoclick.start_delay_secs = secs;
                self.autoclick.delay_input = secs.to_string();
                self.sync_autoclick_worker();
            }
            Message::AutoClickSelectStartDelay(secs) => {
                let clamped = secs.min(86_400);
                self.config.autoclick.start_delay_secs = clamped;
                self.autoclick.delay_input = clamped.to_string();
                self.sync_autoclick_worker();
                return self.save_config_async();
            }
            Message::AutoClickSetStartDelayInput(value) => {
                let digits: String = value
                    .chars()
                    .filter(|ch| ch.is_ascii_digit())
                    .take(6)
                    .collect();
                self.autoclick.delay_input = digits.clone();
                let parsed = if digits.is_empty() {
                    Some(0)
                } else {
                    digits.parse::<u32>().ok()
                };
                if let Some(secs) = parsed {
                    let clamped = secs.min(86_400);
                    self.config.autoclick.start_delay_secs = clamped;
                    if clamped != secs {
                        self.autoclick.delay_input = clamped.to_string();
                    }
                    self.sync_autoclick_worker();
                    return self.save_config_async();
                }
            }
            Message::AutoClickSetLimit(limit) => {
                let clamped = limit.min(1_000_000);
                self.config.autoclick.click_limit = clamped;
                self.autoclick.limit_input = format_limit_input(clamped);
                self.sync_autoclick_worker();
                return self.save_config_async();
            }
            Message::AutoClickSetLimitInput(value) => {
                let digits: String = value
                    .chars()
                    .filter(|ch| ch.is_ascii_digit())
                    .take(7)
                    .collect();
                self.autoclick.limit_input = digits.clone();
                if let Ok(parsed) = digits.parse::<u32>()
                    && parsed >= 1
                {
                    let clamped = parsed.min(1_000_000);
                    self.config.autoclick.click_limit = clamped;
                    if clamped != parsed {
                        self.autoclick.limit_input = clamped.to_string();
                    }
                    self.sync_autoclick_worker();
                    return self.save_config_async();
                }
            }
            Message::AutoClickCommit => {
                return self.save_config_async();
            }
            _ => {}
        }
        Task::none()
    }
}

fn format_limit_input(limit: u32) -> String {
    if limit == 0 {
        String::new()
    } else {
        limit.to_string()
    }
}

fn clamp_capture_coordinate(value: f32, dimension: u32) -> u32 {
    if !value.is_finite() {
        return 0;
    }
    let max = dimension.saturating_sub(1) as f32;
    value.round().clamp(0.0, max) as u32
}

fn append_script_commands(content: &mut text_editor::Content, commands: &str) {
    let existing = content.text();
    let mut insertion = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        insertion.push('\n');
    }
    insertion.push_str(commands);
    if !insertion.ends_with('\n') {
        insertion.push('\n');
    }
    content.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
    content.perform(text_editor::Action::Edit(text_editor::Edit::Paste(
        Arc::new(insertion),
    )));
}
