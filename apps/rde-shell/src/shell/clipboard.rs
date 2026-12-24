//! Histórico de clipboard do shell.
//!
//! Os últimos 10 textos copiados ficam apenas na memória do processo. O
//! conteúdo é obtido por `ext_data_control_v1` (sem depender de foco) e itens
//! descartados são zerados. Só itens fixados são persistidos, e somente se a
//! opção de segurança correspondente estiver habilitada nas Configurações.

use super::*;
use crate::ui::ClipboardEntry;
use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use rde_core::ClipboardConfig;
use rde_platform::clipboard::{ClipboardEvent, ExtClipboard, MAX_HISTORY_ITEM_BYTES};
use rde_platform::clipboard_history::{self, MAX_PINNED_ITEMS};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use zeroize::Zeroize;

/// Quantidade máxima de itens exibidos no popup.
pub const HISTORY_LIMIT: usize = 10;

#[derive(Clone)]
pub struct ClipboardEventsKey {
    rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<ClipboardEvent>>>>,
}

impl Hash for ClipboardEventsKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (Arc::as_ptr(&self.rx) as usize).hash(state);
    }
}

pub fn events_subscription(key: &ClipboardEventsKey) -> Subscription<Message> {
    Subscription::run_with(key.clone(), clipboard_stream)
}

fn clipboard_stream(
    key: &ClipboardEventsKey,
) -> iced::futures::stream::BoxStream<'static, Message> {
    let rx = key.rx.lock().ok().and_then(|mut guard| guard.take());
    Box::pin(iced::futures::stream::unfold(rx, |state| async move {
        let mut rx = state?;
        let event = rx.next().await?;
        Some((Message::ClipboardEvent(event), Some(rx)))
    }))
}

pub struct ClipboardState {
    pub entries: Vec<ClipboardEntry>,
    pub error: Option<String>,
    events: ClipboardEventsKey,
    service: Option<ExtClipboard>,
    show_active: bool,
    pins_allowed: bool,
    pins_loaded: bool,
}

impl ClipboardState {
    pub fn new(config: &ClipboardConfig) -> Self {
        let (events_tx, events_rx) = mpsc::unbounded();
        let service = ExtClipboard::connect_watching(events_tx);
        let mut state = Self {
            entries: Vec::new(),
            error: None,
            events: ClipboardEventsKey {
                rx: Arc::new(Mutex::new(Some(events_rx))),
            },
            service,
            show_active: false,
            pins_allowed: false,
            pins_loaded: false,
        };
        state.apply_config(config);
        state
    }

    pub fn events_key(&self) -> &ClipboardEventsKey {
        &self.events
    }

    /// Aplica a configuração vinda do Settings: liga/desliga a captura,
    /// limpa o histórico ao desabilitar e controla a permissão de pins.
    pub fn apply_config(&mut self, config: &ClipboardConfig) {
        let show = config.show_history;
        let allow_pins = show && config.allow_pinned_storage;

        if !show {
            self.entries.clear();
        }

        if !allow_pins {
            // Sem permissão explícita, nenhum texto pode sobrar em disco.
            let _ = clipboard_history::clear_pins();
            for entry in &mut self.entries {
                entry.pinned = false;
            }
            self.pins_loaded = false;
        } else if !self.pins_loaded {
            for pin in clipboard_history::load_pins() {
                self.insert_entry(pin, true, false);
            }
            self.pins_loaded = true;
        }
        self.pins_allowed = allow_pins;

        if show != self.show_active {
            if let Some(service) = &mut self.service {
                service.set_watching(show);
            }
            self.show_active = show;
        }
        if show {
            self.error = None;
        }
    }

    pub fn handle_event(&mut self, event: ClipboardEvent) {
        match event {
            ClipboardEvent::Text(Some(text)) => self.record(text),
            // A seleção apenas ficou vazia: o histórico continua disponível.
            ClipboardEvent::Text(None) | ClipboardEvent::Primary(_) => {}
        }
    }

    fn record(&mut self, text: String) {
        if !self.show_active || text.trim().is_empty() || text.len() > MAX_HISTORY_ITEM_BYTES {
            return;
        }
        self.insert_entry(text, false, true);
    }

    fn insert_entry(&mut self, text: String, pinned: bool, persist: bool) {
        if let Some(position) = self.entries.iter().position(|entry| entry.text == text) {
            let mut existing = self.entries.remove(position);
            existing.pinned |= pinned;
            self.entries.insert(0, existing);
        } else {
            self.entries.insert(0, ClipboardEntry { text, pinned });
        }

        let mut evicted_pin = false;
        while self.entries.len() > HISTORY_LIMIT {
            if let Some(position) = self.entries.iter().rposition(|entry| !entry.pinned) {
                self.entries.remove(position);
            } else if self.entries.pop().is_some() {
                evicted_pin = true;
            }
        }
        if persist && evicted_pin {
            self.persist_pins();
        }
    }

    fn persist_pins(&mut self) {
        if !self.pins_allowed {
            let _ = clipboard_history::clear_pins();
            return;
        }
        let mut pins: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| entry.pinned)
            .take(MAX_PINNED_ITEMS)
            .map(|entry| entry.text.clone())
            .collect();
        let result = clipboard_history::save_pins(&pins);
        for pin in &mut pins {
            pin.zeroize();
        }
        match result {
            Ok(()) => {
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
    }

    pub fn select(&mut self, index: usize) {
        let Some(mut text) = self.entries.get(index).map(|entry| entry.text.clone()) else {
            return;
        };
        let result = match &mut self.service {
            Some(service) => service.write_text(text.clone()),
            None => Err("serviço de clipboard indisponível neste compositor".to_string()),
        };
        text.zeroize();
        match result {
            Ok(()) => {
                self.error = None;
                if index > 0 {
                    let entry = self.entries.remove(index);
                    self.entries.insert(0, entry);
                }
            }
            Err(err) => self.error = Some(err),
        }
    }

    pub fn toggle_pin(&mut self, index: usize) {
        if !self.pins_allowed {
            return;
        }
        let Some(entry) = self.entries.get_mut(index) else {
            return;
        };
        entry.pinned = !entry.pinned;
        self.persist_pins();
    }

    pub fn delete(&mut self, index: usize) {
        if index >= self.entries.len() {
            return;
        }
        let removed = self.entries.remove(index);
        let was_pinned = removed.pinned;
        drop(removed);
        if was_pinned {
            self.persist_pins();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.persist_pins();
    }
}

impl Shell {
    pub(super) fn handle_clipboard(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleClipboardHistory => {
                if !self.config.clipboard.show_history {
                    return Task::none();
                }
                let open = !matches!(self.overlays.surface, Overlay::ClipboardHistory);
                self.overlays.surface = if open {
                    Overlay::ClipboardHistory
                } else {
                    Overlay::None
                };
                if open {
                    self.animations.start(Surface::ClipboardHistory);
                }
                self.launcher.close();
            }
            Message::ClipboardEvent(event) => self.clipboard.handle_event(event),
            Message::ClipboardSelect(index) => self.clipboard.select(index),
            Message::ClipboardTogglePin(index) => self.clipboard.toggle_pin(index),
            Message::ClipboardDelete(index) => self.clipboard.delete(index),
            Message::ClipboardClear => self.clipboard.clear(),
            _ => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> ClipboardState {
        let (_tx, rx) = mpsc::unbounded();
        ClipboardState {
            entries: Vec::new(),
            error: None,
            events: ClipboardEventsKey {
                rx: Arc::new(Mutex::new(Some(rx))),
            },
            service: None,
            show_active: true,
            pins_allowed: false,
            pins_loaded: true,
        }
    }

    #[test]
    fn history_keeps_at_most_ten_and_dedups_by_moving_to_front() {
        let mut state = test_state();
        for index in 0..12 {
            state.record(format!("item {index}"));
        }
        assert_eq!(state.entries.len(), HISTORY_LIMIT);
        assert_eq!(state.entries[0].text, "item 11");
        assert_eq!(state.entries[9].text, "item 2");
        assert!(!state.entries.iter().any(|entry| entry.text == "item 0"));

        state.record("item 5".to_string());
        assert_eq!(state.entries.len(), HISTORY_LIMIT);
        assert_eq!(state.entries[0].text, "item 5");
        assert_eq!(
            state
                .entries
                .iter()
                .filter(|entry| entry.text == "item 5")
                .count(),
            1
        );
    }

    #[test]
    fn evicts_unpinned_before_pinned_items() {
        let mut state = test_state();
        state.insert_entry("fixo".to_string(), true, false);
        for index in 0..9 {
            state.insert_entry(format!("item {index}"), false, false);
        }
        assert_eq!(state.entries.len(), HISTORY_LIMIT);
        state.record("novo".to_string());
        assert_eq!(state.entries.len(), HISTORY_LIMIT);
        assert!(
            state
                .entries
                .iter()
                .any(|entry| entry.text == "fixo" && entry.pinned)
        );
        assert_eq!(state.entries[0].text, "novo");
        assert!(!state.entries.iter().any(|entry| entry.text == "item 0"));
    }

    #[test]
    fn ignores_empty_and_huge_items() {
        let mut state = test_state();
        state.record("   ".to_string());
        assert!(state.entries.is_empty());
        state.record("x".repeat(MAX_HISTORY_ITEM_BYTES + 1));
        assert!(state.entries.is_empty());
    }
}
