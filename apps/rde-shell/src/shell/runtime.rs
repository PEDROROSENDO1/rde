//! Componente do shell: relógio, configuração, catálogo e animações.

use super::*;

impl Shell {
    /// Reavalia a janela programada com o relógio local e envia a temperatura
    /// efetiva ao worker de gamma (que ignora valores repetidos).
    fn sync_night_light(&mut self) {
        let minutes = local_minutes_now();
        self.night_light
            .set_temperature(self.config.night_light.active_temperature_at(minutes));
    }

    /// Handler do grupo `runtime`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_runtime(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                self.clock = ui::time_text(self.config.top_bar.show_seconds);
                let date = ui::date_text();
                if date != self.date {
                    self.date = date;
                }
                self.sync_night_light();
            }
            Message::HardwareTick => {
                self.hardware.status.refresh();
                let mut tasks = Vec::new();
                // `pactl`/`wpctl` podem bloquear: ler os níveis reais fora da
                // thread da UI e devolver por mensagem.
                tasks.push(Task::perform(
                    async { rde_platform::status::read_audio_levels() },
                    |(output, source)| Message::AudioLevelsSynced { output, source },
                ));

                if self.hardware.battery_history.record(
                    self.hardware.status.battery.as_ref(),
                    system::battery::now_unix(),
                ) {
                    // A amostra é calculada aqui (barato, em memória), mas a
                    // escrita em disco roda fora da thread da UI.
                    let samples = self.hardware.battery_history.samples.clone();
                    tasks.push(Task::perform(
                        async move {
                            system::battery::BatteryHistory::save_samples(&samples);
                        },
                        |()| Message::Noop,
                    ));
                }

                if self.hardware.battery_history.revision() != self.hardware.battery_graph_revision
                {
                    self.hardware.battery_graph = self.hardware.battery_history.graph(56);
                    self.hardware.battery_graph_revision = self.hardware.battery_history.revision();
                }

                return Task::batch(tasks);
            }
            Message::ConfigChanged => {
                if matches!(
                    self.overlays.surface,
                    Overlay::MenuBar(_) | Overlay::DockMenu(_)
                ) {
                    self.overlays.close();
                }
                let next = RdeConfig::load();
                let pinned_changed = next.pinned_apps != self.config.pinned_apps;
                let clipboard_changed = next.clipboard != self.config.clipboard;
                let update_auto_was = self.config.update.auto_check;
                let update_auto_now = next.update.auto_check;
                let local_autoclick = self.config.autoclick.clone();
                let autoclick_changed = next.autoclick != local_autoclick;
                let script_dirty = self.autoclick.script_dirty;
                let tokens = ThemeTokens::load_for(next.theme_mode);
                self.theme = RdeTheme::from_tokens(tokens);
                self.config = next;
                self.sync_screen_timeouts();
                if clipboard_changed {
                    self.clipboard.apply_config(&self.config.clipboard);
                    if !self.config.clipboard.show_history
                        && matches!(self.overlays.surface, Overlay::ClipboardHistory)
                    {
                        self.overlays.close();
                    }
                }
                self.sync_night_light();
                // O Settings só altera `show_button`; se o shell tem edições
                // locais ainda não gravadas do script/preferências, preserva-as
                // ao receber a notificação do arquivo.
                if script_dirty {
                    let show_button = self.config.autoclick.show_button;
                    self.config.autoclick = local_autoclick;
                    self.config.autoclick.show_button = show_button;
                }
                if autoclick_changed {
                    self.autoclick
                        .sync_script_from_config(&self.config.autoclick);
                    if self.config.autoclick.mode != rde_core::AutoClickMode::Script {
                        self.autoclick.cancel_capture();
                    }
                    if !self.config.autoclick.show_button {
                        if self.overlays.autoclick_open() {
                            self.overlays.close();
                        }
                        self.autoclick.cancel_capture();
                        self.autoclick.stop();
                    } else if self.autoclick.is_active() {
                        self.sync_autoclick_worker();
                    }
                }
                if pinned_changed {
                    // Só os fixados que ainda não têm ícone são resolvidos; o
                    // tema não deve disparar uma varredura de ícones.
                    self.ensure_pinned_icons();
                }
                self.rebuild_dock();
                self.rebuild_launcher_results();
                tracing::info!("configuração recarregada");
                let mut task = self.apply_layer_geometry();
                if update_auto_was != update_auto_now {
                    if update_auto_now {
                        self.update.last_check = None;
                        task = Task::batch([task, Task::done(Message::UpdateCheckNow)]);
                    } else {
                        self.update.available = None;
                        if matches!(self.overlays.surface, Overlay::UpdatePrompt(_)) {
                            self.overlays.close();
                        }
                    }
                }
                return task;
            }
            Message::MainWindowResolved(Some(id)) => {
                self.layer.top_bar_window = Some(id);
                return self.apply_layer_geometry();
            }
            Message::MainWindowResolved(None) => {}
            Message::AppsChanged => {
                // O parse/cache do catálogo pode levar dezenas de ms; roda no
                // executor e volta como mensagem.
                return Task::perform(async { AppCatalog::load_cached() }, Message::CatalogLoaded);
            }
            Message::CatalogLoaded(catalog) => {
                self.apps.catalog = Arc::new(catalog);
                self.apps.catalog_revision = self.apps.catalog_revision.wrapping_add(1);
                self.apps.refresh_catalog_identities();
                let revision = self.apps.catalog_revision;
                let catalog = Arc::clone(&self.apps.catalog);
                self.rebuild_dock();
                self.rebuild_launcher_results();
                tracing::info!(
                    apps = self.apps.catalog.apps().len(),
                    revision,
                    "catálogo de aplicativos atualizado"
                );
                return Task::perform(async move { resolve_icons(catalog) }, move |icons| {
                    Message::IconsLoaded { revision, icons }
                });
            }
            Message::IconsLoaded { revision, icons } => {
                if revision == self.apps.catalog_revision {
                    self.apps.icons = icons;
                    self.ensure_pinned_icons();
                    self.rebuild_dock();
                    tracing::debug!(icons = self.apps.icons.len(), "ícones atualizados");
                } else {
                    tracing::debug!(
                        revision,
                        current = self.apps.catalog_revision,
                        "ícones de um catálogo antigo ignorados"
                    );
                }
            }
            Message::Noop | Message::Redraw(_) => {}
            Message::AnimTick => {
                let now = Instant::now();
                self.animations.step(now);
                let tick = self.tick_dock_animation(now);
                if self.launcher.focus_pending {
                    self.launcher.focus_pending = false;
                    if self.launcher.open {
                        return Task::batch([tick, focus_search()]);
                    }
                }
                return tick;
            }
            _ => {}
        }
        Task::none()
    }
}
