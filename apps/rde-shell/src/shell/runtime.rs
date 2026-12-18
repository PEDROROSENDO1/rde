//! Componente do shell: relógio, configuração, catálogo e animações.

use super::*;

impl Shell {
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
            }
            Message::HardwareTick => {
                self.hardware.status.refresh();
                self.hardware.status.sync_audio_levels();
                let mut tasks = Vec::new();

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
                let tokens = ThemeTokens::load_for(next.theme_mode);
                self.theme = RdeTheme::from_tokens(tokens);
                self.config = next;
                if pinned_changed {
                    // Só os fixados que ainda não têm ícone são resolvidos; o
                    // tema não deve disparar uma varredura de ícones.
                    self.ensure_pinned_icons();
                }
                self.rebuild_dock();
                self.rebuild_launcher_results();
                tracing::info!("configuração recarregada");
                return self.apply_layer_geometry();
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
            Message::Noop | Message::Redraw => {}
            Message::AnimTick => {
                self.animations.step(Instant::now());
                if self.launcher.focus_pending {
                    self.launcher.focus_pending = false;
                    if self.launcher.open {
                        return focus_search();
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }
}
